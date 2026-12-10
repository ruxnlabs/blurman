//! Owns the glass windows. Every WinRT and HWND call for the effect stays on this thread.

use crate::glass::{GlassPane, GlassSession};
use crate::hotkey::{self, Combo};
use crate::ipc::{
    host_class, msg_environment, msg_reload, msg_settings, msg_show, msg_shutdown, msg_tweak,
};
use crate::mapping::{self, FocusLook, Look, SavedStyle, TintSource};
use crate::rules::{self, HotkeyAction, PersistedWindow, Rule, Settings, Store};
use crate::shared::{Shared, Tweak};
use crate::system;
use crate::target::{self, LiveWindow};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetAncestor, GetMessageW, KillTimer, PostMessageW, RegisterClassExW, SetTimer,
    TranslateMessage, CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE,
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE,
    EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, GA_ROOT, MSG, MSGFLT_ALLOW, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_DWMCOLORIZATIONCOLORCHANGED, WM_ENDSESSION, WM_HOTKEY,
    WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

/// Backstop while a window is waiting to become a normal app window. Moves arrive as events.
const SCAN_FAST_MS: u32 = 250;
/// Backstop once nothing is waiting. Events still move, show, and restack the glass.
const SCAN_IDLE_MS: u32 = 1000;
const SCAN_TIMER: usize = 1;
/// Coalesce state.json writes so a burst of new windows is one write.
const PERSIST_TIMER: usize = 2;
const PERSIST_MS: u32 = 150;
/// Focus is reported before Windows finishes the z-order change. Restack again once it has.
const SETTLE_TIMER: usize = 3;
const SETTLE_MS: u32 = 100;
/// How long a window faded at creation may go without becoming a normal app window before it
/// is put back. Covers hidden helper windows and splash screens.
const EARLY_WAIT: Duration = Duration::from_secs(3);
/// How long a faded window may sit on screen without becoming a normal app window. Apps title
/// a new window as they show it, so a window still untitled by now stays untitled, and it would
/// otherwise look faded with no glass behind it.
const SHOWN_WAIT: Duration = Duration::from_secs(1);
/// Steps a window's alpha toward its goal when focus moves or a peek starts or ends.
const FADE_TIMER: usize = 4;
const FADE_MS: u32 = 15;
/// Watches for the peek key to be let go. Windows reports the press but not the release.
const PEEK_TIMER: usize = 5;
const PEEK_MS: u32 = 30;
/// Checks battery saver, Do not disturb, and the schedule while auto-pause is on.
const DEPTH_TIMER: usize = 7;
/// Shown, hidden and minimized windows change the depth stack; a burst restacks once, after this.
const DEPTH_MS: u32 = 30;

const CONDITIONS_TIMER: usize = 6;
const CONDITIONS_MS: u32 = 2000;
/// How long a reason must hold before it pauses. Windows turns Do not disturb on for a moment
/// when a window covers the screen, and that should not strip and restore every pane.
const CONDITION_HOLD: Duration = Duration::from_millis(1500);
/// How far one press of More or Less see-through moves the rule.
const GLASS_STEP: u8 = 5;
/// How long a window that could not be frosted is left alone before it is tried again. An app
/// that was busy starting, or not responding, is usually ready by then.
const RETRY_REFUSED: Duration = Duration::from_secs(10);

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    /// Window events that arrived while the engine was busy, as (event, HWND).
    static EVENTS: RefCell<VecDeque<(u32, isize)>> = const { RefCell::new(VecDeque::new()) };
    /// Windows is ending Blurman (see `end_session`), so the engine does nothing more.
    static SESSION_ENDING: Cell<bool> = const { Cell::new(false) };
    /// For `end_session`, which runs in the host window's procedure.
    static SHARED: RefCell<Option<Arc<Shared>>> = const { RefCell::new(None) };
}

/// Runs `f` on this thread's engine, then any window events that arrived meanwhile. Skipped if
/// the engine is already busy, which happens when a call is re-entered while a cross-process
/// call is waiting; the next scan catches up.
fn with_engine(f: impl FnOnce(&mut Engine)) {
    if SESSION_ENDING.with(Cell::get) {
        return;
    }
    let ran = ENGINE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return false;
        };
        if let Some(engine) = slot.as_mut() {
            f(engine);
        }
        true
    });
    if ran {
        drain_events();
    }
}

/// Window events arrive in the middle of cross-process calls, when the engine is busy. They
/// wait here instead of being dropped, so a window created in that moment is still faded.
fn queue_event(event: u32, hwnd: isize) {
    EVENTS.with(|events| {
        let mut events = events.borrow_mut();
        if !events.contains(&(event, hwnd)) {
            events.push_back((event, hwnd));
        }
    });
    drain_events();
}

fn drain_events() {
    ENGINE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return;
        };
        let Some(engine) = slot.as_mut() else {
            EVENTS.with(|events| events.borrow_mut().clear());
            return;
        };
        while let Some((event, hwnd)) = EVENTS.with(|events| events.borrow_mut().pop_front()) {
            engine.on_event(event, target::hwnd_of(hwnd));
        }
    });
}

struct Tracked {
    pid: u32,
    process_start: u64,
    process: String,
    saved: SavedStyle,
    look: Look,
    focus: FocusLook,
    /// The window alpha on screen now, and where a fade is taking it.
    alpha: u8,
    goal: u8,
    pane: GlassPane,
}

impl Tracked {
    /// Returns whether the glass was restacked. A pane already under the window is left alone.
    fn follow(&mut self, hwnd: HWND) -> bool {
        if target::is_out_of_view(hwnd) {
            self.pane.hide();
            false
        } else {
            self.pane
                .place_under(hwnd, target::frame_bounds(hwnd), target::is_topmost(hwnd))
        }
    }
}

/// A window faded at creation: its original style, when the fade went on, and when it was first
/// seen on screen.
struct EarlyFade {
    saved: PersistedWindow,
    since: Instant,
    in_view_since: Option<Instant>,
}

struct Engine {
    shared: Arc<Shared>,
    glass: GlassSession,
    store: Store,
    tracked: HashMap<isize, Tracked>,
    /// Windows of ruled apps faded the moment they were created, waiting to be shown and titled
    /// so they can get their glass. Keeps the original style and when the fade went on.
    early: HashMap<isize, EarlyFade>,
    /// Windows whose early fade ran out, as (pid, process start). Not faded early again, so a
    /// window that is never frosted does not flash faded every time it is shown.
    passed_over: HashMap<isize, (u32, u64)>,
    /// Original styles remembered from an earlier run, keyed by HWND.
    prior: HashMap<isize, PersistedWindow>,
    /// Windows that refused the effect, as (pid, process start, when). They are not retried on
    /// every scan, but they are tried again after [`RETRY_REFUSED`].
    refused: HashMap<isize, (u32, u64, Instant)>,
    /// Original styles of windows Blurman let go of while they were still open, as when one goes
    /// fullscreen. An app can save its style while it is faded and write it back later, which
    /// leaves Blurman's own layered bit on the window; this says the bit is ours, not the app's.
    let_go: HashMap<isize, PersistedWindow>,
    persisted: Vec<PersistedWindow>,
    /// Latest state.json contents waiting out the coalesce window.
    pending_state: Option<Vec<PersistedWindow>>,
    persist_armed: bool,
    /// Timer interval last handed to SetTimer. Zero until the host window exists.
    scan_ms: u32,
    /// A one-shot restack is waiting, so focus that landed early gets another pass.
    settle_armed: bool,
    /// Rules currently skipped because every window is fullscreen, and the status that says so.
    fullscreen_apps: Vec<String>,
    fullscreen_status: Option<String>,
    /// Shortcuts and auto-pause, from settings.json.
    settings: Settings,
    /// Shortcuts registered with Windows, by action.
    combos: Vec<(HotkeyAction, Combo)>,
    /// The top-level window that has focus.
    focused: isize,
    /// The peek shortcut while it is held. Every frosted app shows solid until it is let go.
    peeking: Option<Combo>,
    fading: bool,
    /// Why every app is put back without a manual pause, like battery saver.
    auto_reason: Option<String>,
    /// A reason first seen at this time, waiting to hold for [`CONDITION_HOLD`].
    pending_reason: Option<(String, Instant)>,
    /// Do not disturb or presentation mode as last read while another app was in front.
    quiet_seen: Option<String>,
    /// Depth of field: glass in front of the windows behind the one you use.
    depth: crate::depth::Depth,
    depth_armed: bool,
}

pub fn run(shared: Arc<Shared>) {
    let host = match create_host() {
        Ok(hwnd) => hwnd,
        Err(err) => {
            shared.set_status(err);
            shared.worker_done.store(true, Ordering::SeqCst);
            return;
        }
    };
    SHARED.with(|slot| *slot.borrow_mut() = Some(shared.clone()));
    rules::clear_stale_temp_files();
    let engine = Engine::new(shared.clone());
    ENGINE.with(|slot| *slot.borrow_mut() = Some(engine));
    with_engine(Engine::reload);
    let hooks = install_hooks();
    shared.host.store(host.0 as isize, Ordering::SeqCst);
    // The first reconcile ran before the host existed, so it could not arm the scan timer,
    // register shortcuts, or watch for auto-pause.
    with_engine(Engine::update_scan_rate);
    with_engine(Engine::apply_settings);

    let reload = msg_reload();
    let show = msg_show();
    let shutdown = msg_shutdown();
    let tweak = msg_tweak();
    let settings = msg_settings();
    let environment = msg_environment();
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.hwnd == host {
            let timer = (message.message == WM_TIMER).then_some(message.wParam.0);
            match timer {
                Some(SCAN_TIMER) => with_engine(Engine::reconcile),
                Some(PERSIST_TIMER) => with_engine(Engine::flush_persist),
                Some(SETTLE_TIMER) => with_engine(Engine::settle),
                Some(FADE_TIMER) => with_engine(Engine::fade_step),
                Some(PEEK_TIMER) => with_engine(Engine::check_peek),
                Some(CONDITIONS_TIMER) => with_engine(Engine::check_conditions),
                Some(DEPTH_TIMER) => with_engine(Engine::depth_timer),
                _ => {}
            }
            if message.message == reload {
                with_engine(Engine::reload);
            } else if message.message == show {
                shared.show_window();
            } else if message.message == tweak {
                with_engine(Engine::apply_tweak);
            } else if message.message == settings {
                with_engine(Engine::apply_settings);
            } else if message.message == environment {
                with_engine(Engine::environment_changed);
            } else if message.message == WM_HOTKEY {
                let id = message.wParam.0;
                with_engine(|engine| engine.on_hotkey(id));
            } else if message.message == shutdown {
                break;
            }
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    for hook in hooks {
        unsafe {
            let _ = UnhookWinEvent(hook);
        }
    }
    for action in HotkeyAction::ALL {
        hotkey::unregister(host, action as i32);
    }
    with_engine(Engine::restore_all);
    ENGINE.with(|slot| slot.borrow_mut().take());
    shared.host.store(0, Ordering::SeqCst);
    unsafe {
        let _ = DestroyWindow(host);
    }
    shared.worker_done.store(true, Ordering::SeqCst);
}

/// Put back every window a crashed or killed Blurman left faded. Used when no Blurman is running.
pub fn restore_leftovers() {
    // A window whose app is not responding keeps its entry, for the next start to put back.
    let waiting: Vec<PersistedWindow> = rules::load_state()
        .into_iter()
        .filter(|saved| {
            target::window_alive(saved.hwnd, saved.pid, saved.process_start)
                && !target::restore_alpha(target::hwnd_of(saved.hwnd), &saved.saved_style())
        })
        .collect();
    let _ = rules::save_state(&waiting);
}

impl Engine {
    fn new(shared: Arc<Shared>) -> Self {
        let prior: HashMap<isize, PersistedWindow> = rules::load_state()
            .into_iter()
            .map(|window| (window.hwnd, window))
            .collect();
        let mut persisted: Vec<PersistedWindow> = prior.values().cloned().collect();
        persisted.sort_by_key(|window| window.hwnd);
        Self {
            shared,
            glass: GlassSession::new(),
            store: Store::default(),
            tracked: HashMap::new(),
            early: HashMap::new(),
            passed_over: HashMap::new(),
            prior,
            refused: HashMap::new(),
            let_go: HashMap::new(),
            persisted,
            pending_state: None,
            persist_armed: false,
            scan_ms: 0,
            settle_armed: false,
            fullscreen_apps: Vec::new(),
            fullscreen_status: None,
            settings: rules::load_settings(),
            combos: Vec::new(),
            focused: system::foreground_root().map_or(0, |hwnd| hwnd.0 as isize),
            peeking: None,
            fading: false,
            auto_reason: None,
            pending_reason: None,
            quiet_seen: None,
            depth: crate::depth::Depth::default(),
            depth_armed: false,
        }
    }

    /// Paused by hand, or by an auto-pause condition.
    fn paused(&self) -> bool {
        self.store.paused || self.auto_reason.is_some()
    }

    fn host(&self) -> Option<HWND> {
        let hwnd = target::hwnd_of(self.shared.host.load(Ordering::SeqCst));
        (!hwnd.0.is_null()).then_some(hwnd)
    }

    fn reload(&mut self) {
        // A file that cannot be read just now is not a file with no rules. Keep frosting by the
        // rules already loaded, and say so.
        match rules::read() {
            Ok(store) => self.store = store,
            Err(err) => {
                self.shared.set_status(err);
                return;
            }
        }
        self.refused.clear();
        self.passed_over.clear();
        // The window looks at this every second, and reads the rules again when it changed.
        self.shared.rules_generation.fetch_add(1, Ordering::SeqCst);
        self.shared
            .set_status(rules::take_recovery_note().unwrap_or_default());
        // The status line was just cleared, so apps that are still fullscreen are named again.
        self.fullscreen_apps.clear();
        self.fullscreen_status = None;
        self.reconcile();
        self.shared.sync_tray();
    }

    /// The rules as saved, for a shortcut to change. The window may have saved since the last
    /// reload. A file that cannot be read is left alone and reported: saving a change over it
    /// would lose every rule.
    fn rules_to_edit(&self) -> Option<Store> {
        match rules::read() {
            Ok(store) => Some(store),
            Err(err) => {
                self.shared.set_status(err);
                None
            }
        }
    }

    /// Write rules changed from here, by a shortcut, and pick them up like any other edit.
    fn save_and_reload(&mut self, store: &Store) {
        match rules::save(store) {
            Ok(()) => self.reload(),
            Err(err) => self
                .shared
                .set_status(format!("Could not save rules: {err}")),
        }
    }

    fn reconcile(&mut self) {
        // Depth of field touches no other app's window, so it runs in a dry run too.
        self.update_depth();
        if dry_run() {
            return;
        }
        if self.paused() {
            self.note_fullscreen(Vec::new());
            self.restore_all();
            self.update_scan_rate();
            return;
        }
        // A focus change can arrive with no event, as when the shell takes focus. The scan
        // catches it, so a window shown solid while focused does not stay solid.
        if let Some(front) = system::foreground_root() {
            if front.0 as isize != self.focused {
                self.note_focus(front);
            }
        }

        let scan = target::windows_for_rules(&self.store.rules);
        self.note_fullscreen(scan.fullscreen_only);
        let wanted = scan.wanted;
        let wanted_ids: HashSet<isize> = wanted.iter().map(|(window, _)| window.hwnd).collect();

        let stale: Vec<isize> = self
            .tracked
            .keys()
            .copied()
            .filter(|hwnd| !wanted_ids.contains(hwnd))
            .collect();
        for hwnd in stale {
            self.drop_tracked(hwnd);
        }

        let stale_prior: Vec<isize> = self
            .prior
            .keys()
            .copied()
            .filter(|hwnd| !wanted_ids.contains(hwnd))
            .collect();
        for hwnd in stale_prior {
            if let Some(saved) = self.prior.remove(&hwnd) {
                self.put_back(saved);
            }
        }

        self.refused.retain(|hwnd, _| wanted_ids.contains(hwnd));
        self.let_go
            .retain(|_, saved| target::window_alive(saved.hwnd, saved.pid, saved.process_start));
        for (window, rule) in wanted {
            let reused = self.tracked.get(&window.hwnd).is_some_and(|tracked| {
                tracked.pid != window.pid || tracked.process_start != window.process_start
            });
            if reused {
                self.drop_tracked(window.hwnd);
            }
            if self.tracked.contains_key(&window.hwnd) {
                self.sync_existing(&window, &rule);
                continue;
            }
            let waiting = self
                .refused
                .get(&window.hwnd)
                .is_some_and(|(pid, start, at)| {
                    (*pid, *start) == (window.pid, window.process_start)
                        && at.elapsed() < RETRY_REFUSED
                });
            if waiting {
                continue;
            }
            let key = (window.hwnd, window.pid, window.process_start);
            if let Err(err) = self.attach(window, &rule) {
                self.shared.set_status(err);
                self.refused.insert(key.0, (key.1, key.2, Instant::now()));
            }
        }
        let now = Instant::now();
        let mut expired = Vec::new();
        for (hwnd, early) in &mut self.early {
            if wanted_ids.contains(hwnd) {
                continue;
            }
            if early.in_view_since.is_none() && !target::is_out_of_view(target::hwnd_of(*hwnd)) {
                early.in_view_since = Some(now);
            }
            let shown_untitled = early
                .in_view_since
                .is_some_and(|shown| now - shown > SHOWN_WAIT);
            // Titled, and the title is one the rule skips: put it back now, not in a second.
            let title = target::window_title(target::hwnd_of(*hwnd));
            let skipped = !title.is_empty()
                && self
                    .store
                    .rule(&early.saved.process)
                    .is_some_and(|rule| !rule.wants_title(&title));
            if skipped || shown_untitled || now - early.since > EARLY_WAIT {
                expired.push(*hwnd);
            }
        }
        for hwnd in expired {
            if let Some(early) = self.early.get(&hwnd) {
                let owner = (early.saved.pid, early.saved.process_start);
                self.passed_over.insert(hwnd, owner);
            }
            self.drop_early(hwnd);
        }
        self.shared
            .fallback
            .store(self.glass.fallback(), Ordering::SeqCst);
        self.persist(false);
        self.update_scan_rate();
    }

    /// Say which ruled apps are covering the screen. Clears that note when they stop, and leaves
    /// a different status (an attach error) in place.
    fn note_fullscreen(&mut self, names: Vec<String>) {
        if names == self.fullscreen_apps {
            return;
        }
        let previous = self.fullscreen_status.take();
        self.fullscreen_apps = names;
        let message = match self.fullscreen_apps.as_slice() {
            [] => None,
            [one] => Some(format!("{one} is fullscreen, so Blurman left it alone.")),
            many => Some(format!(
                "{} are fullscreen, so Blurman left them alone.",
                many.join(", ")
            )),
        };
        if let Some(message) = message {
            self.fullscreen_status = Some(message.clone());
            self.shared.set_status(message);
            return;
        }
        if let Some(previous) = previous {
            if self.shared.status() == previous {
                self.shared.set_status("");
            }
        }
    }

    fn update_scan_rate(&mut self) {
        let ms = if self.early.is_empty() {
            SCAN_IDLE_MS
        } else {
            SCAN_FAST_MS
        };
        if self.scan_ms == ms {
            return;
        }
        let hwnd = target::hwnd_of(self.shared.host.load(Ordering::SeqCst));
        if hwnd.0.is_null() {
            return;
        }
        self.scan_ms = ms;
        unsafe {
            let _ = SetTimer(Some(hwnd), SCAN_TIMER, ms, None);
        }
    }

    /// Apply slider edits onto the panes already up. The rules file is saved by the window,
    /// so this does not enumerate or reload.
    fn apply_tweak(&mut self) {
        for tweak in self.shared.take_tweaks() {
            self.apply_one_tweak(tweak);
        }
    }

    fn apply_one_tweak(&mut self, tweak: Tweak) {
        let paused = self.paused();
        let applied = {
            let Some(rule) = self.store.rule_mut(&tweak.process) else {
                return;
            };
            rule.look = tweak.look.clamped();
            if !rule.enabled || paused {
                None
            } else {
                Some((rule.look, rule.focus, rule.process.clone()))
            }
        };
        let Some((look, focus, process)) = applied else {
            return;
        };
        let keys: Vec<isize> = self
            .tracked
            .iter()
            .filter(|(_, tracked)| tracked.process.eq_ignore_ascii_case(&process))
            .map(|(hwnd, _)| *hwnd)
            .collect();
        for key in keys {
            self.apply_to(key, &look, focus);
        }
    }

    /// The alpha a window of a rule with `transparency` and `focus` should have now.
    fn alpha_goal(&self, key: isize, transparency: u8, focus: FocusLook) -> u8 {
        mapping::window_alpha(
            transparency,
            focus,
            key == self.focused,
            self.peeking.is_some(),
        )
    }

    fn apply_to(&mut self, key: isize, look: &Look, focus: FocusLook) {
        let goal = self.alpha_goal(key, look.transparency, focus);
        let Engine {
            glass,
            tracked,
            shared,
            ..
        } = self;
        let Some(tracked) = tracked.get_mut(&key) else {
            return;
        };
        apply_values(
            tracked,
            target::hwnd_of(key),
            look,
            focus,
            goal,
            glass,
            shared,
        );
    }

    fn sync_existing(&mut self, window: &LiveWindow, rule: &Rule) {
        self.apply_to(window.hwnd, &rule.look, rule.focus);
        if let Some(tracked) = self.tracked.get_mut(&window.hwnd) {
            tracked.follow(target::hwnd_of(window.hwnd));
        }
    }

    fn attach(&mut self, window: LiveWindow, rule: &Rule) -> Result<(), String> {
        if window.elevated {
            return Err(format!(
                "{} runs as administrator. Run Blurman as administrator to frost it.",
                window.process
            ));
        }
        let hwnd = target::hwnd_of(window.hwnd);
        let saved = self
            .original_style(window.hwnd, window.pid, window.process_start)
            .map_err(|err| format!("{}: {err}", window.process))?;
        let original = PersistedWindow::new(
            window.hwnd,
            window.pid,
            window.process_start,
            window.process.clone(),
            &saved,
        );
        let pane = match self.glass.open(window.bounds, &rule.look) {
            Ok(pane) => pane,
            Err(err) => {
                self.put_back(original);
                return Err(err);
            }
        };
        let alpha = self.alpha_goal(window.hwnd, rule.look.transparency, rule.focus);
        if let Err(err) = target::apply_alpha(hwnd, alpha, &saved, !saved.was_layered) {
            pane.close();
            self.put_back(original);
            return Err(format!("{}: {err}", window.process));
        }
        let mut tracked = Tracked {
            pid: window.pid,
            process_start: window.process_start,
            process: window.process,
            saved,
            look: rule.look,
            focus: rule.focus,
            alpha,
            goal: alpha,
            pane,
        };
        tracked.follow(hwnd);
        self.tracked.insert(window.hwnd, tracked);
        if let Some(warning) = self.glass.take_warning() {
            self.shared.set_status(warning);
        }
        Ok(())
    }

    /// The style `hwnd` had before any Blurman touched it: from the early fade, from an earlier
    /// run, or as it is now. An error for a window whose style cannot be put back.
    fn original_style(
        &mut self,
        hwnd: isize,
        pid: u32,
        process_start: u64,
    ) -> Result<SavedStyle, String> {
        let same =
            |saved: &PersistedWindow| saved.pid == pid && saved.process_start == process_start;
        let early = self.early.remove(&hwnd).map(|early| early.saved);
        let prior = self.prior.remove(&hwnd);
        let let_go = self.let_go.remove(&hwnd);
        if let Some(saved) = early.filter(same).or(prior.filter(same)) {
            return Ok(saved.saved_style());
        }
        // The window as it is now. Only where that cannot be read does the style from the last
        // time Blurman let go of it stand in: a layered bit with nothing set on it is the one
        // Blurman added, written back by the app.
        target::capture_style(target::hwnd_of(hwnd)).or_else(|err| {
            let_go
                .filter(same)
                .map(|saved| saved.saved_style())
                .ok_or(err)
        })
    }

    /// Fade a window of a ruled app right away, before it is shown or titled, so it never
    /// appears solid first. The glass follows once it qualifies as an app window.
    fn fade_early(&mut self, hwnd: HWND) -> bool {
        if dry_run() || target::is_minimized(hwnd) {
            return false;
        }
        let Some(pid) = target::early_candidate(hwnd) else {
            return false;
        };
        let Some(process) = target::process_name(pid) else {
            return false;
        };
        let Some(rule) = self.store.rule(&process).filter(|rule| rule.enabled) else {
            return false;
        };
        // An untitled window cannot be checked against "only these titles" yet, and a new window
        // usually takes focus, so a rule that shows focused windows solid has nothing to fade.
        if !rule.only_titles.is_empty() {
            return false;
        }
        let peeking = self.peeking.is_some();
        let alpha = mapping::window_alpha(rule.look.transparency, rule.focus, true, peeking);
        if alpha == 255 {
            return false;
        }
        let key = hwnd.0 as isize;
        let process_start = target::process_start(pid);
        if self.passed_over.get(&key) == Some(&(pid, process_start)) {
            return false;
        }
        let Ok(saved) = self.original_style(key, pid, process_start) else {
            return false;
        };
        let nudge = !saved.was_layered && !target::is_out_of_view(hwnd);
        if target::apply_alpha(hwnd, alpha, &saved, nudge).is_err() {
            return false;
        }
        let window = PersistedWindow::new(key, pid, process_start, process, &saved);
        self.early.insert(
            key,
            EarlyFade {
                saved: window,
                since: Instant::now(),
                in_view_since: None,
            },
        );
        self.persist(false);
        // A window is waiting, so the slow idle scan is not enough.
        self.update_scan_rate();
        true
    }

    fn on_event(&mut self, event: u32, hwnd: HWND) {
        let key = hwnd.0 as isize;
        if self.depth.on()
            && matches!(
                event,
                EVENT_OBJECT_SHOW
                    | EVENT_OBJECT_HIDE
                    | EVENT_OBJECT_DESTROY
                    | EVENT_OBJECT_CLOAKED
                    | EVENT_OBJECT_UNCLOAKED
                    | EVENT_SYSTEM_MINIMIZESTART
                    | EVENT_SYSTEM_MINIMIZEEND
            )
        {
            self.arm_depth();
        }
        match event {
            EVENT_OBJECT_DESTROY => {
                self.passed_over.remove(&key);
                self.let_go.remove(&key);
                if self.tracked.contains_key(&key) {
                    self.drop_tracked(key);
                    self.persist(false);
                } else if self.early.remove(&key).is_some() {
                    self.persist(false);
                    self.update_scan_rate();
                }
            }
            EVENT_SYSTEM_FOREGROUND => {
                self.stack_foreground(hwnd);
                self.update_depth();
                self.arm_settle();
                self.note_focus(hwnd);
            }
            // New windows of ruled apps are faded as they are created and frosted the moment
            // they appear, are restored, or get their title, instead of on the next scan.
            EVENT_OBJECT_CREATE
            | EVENT_OBJECT_SHOW
            | EVENT_OBJECT_UNCLOAKED
            | EVENT_OBJECT_NAMECHANGE
            | EVENT_SYSTEM_MINIMIZEEND
                if !self.tracked.contains_key(&key) =>
            {
                if self.paused()
                    || self
                        .refused
                        .get(&key)
                        .is_some_and(|(_, _, at)| at.elapsed() < RETRY_REFUSED)
                    || !self.store.rules.iter().any(|rule| rule.enabled)
                {
                    return;
                }
                let faded = self.early.contains_key(&key)
                    || (event != EVENT_OBJECT_NAMECHANGE && self.fade_early(hwnd));
                let ready = if faded {
                    target::is_frostable(hwnd)
                } else {
                    target::frostable_process(hwnd).is_some_and(|process| {
                        self.store
                            .rules
                            .iter()
                            .any(|rule| rule.enabled && rule.process.eq_ignore_ascii_case(&process))
                    })
                };
                if ready {
                    self.reconcile();
                }
            }
            _ => {
                let Some(tracked) = self.tracked.get(&key) else {
                    return;
                };
                // A browser that switches to a skipped tab retitles the window.
                if event == EVENT_OBJECT_NAMECHANGE
                    && self
                        .store
                        .rule(&tracked.process)
                        .is_some_and(Rule::filters_titles)
                {
                    self.reconcile();
                    return;
                }
                if target::is_fullscreen(hwnd) {
                    self.drop_tracked(key);
                    self.persist(false);
                } else if let Some(tracked) = self.tracked.get_mut(&key) {
                    tracked.follow(hwnd);
                }
            }
        }
    }

    /// Remember the window that has focus, and fade the windows whose look depends on it.
    fn note_focus(&mut self, hwnd: HWND) {
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        let root = if root.0.is_null() { hwnd } else { root };
        let key = root.0 as isize;
        // The tray's "Frost the last app" means a real app, not Blurman, the taskbar, or Start.
        if is_app_window(root) {
            self.shared.last_app.store(key, Ordering::SeqCst);
        }
        // A shortcut is only recorded while the Blurman window is in front. The window says
        // when it stops, but a minimized window draws no frame to say it in, and the shortcuts
        // would stay off.
        if key != self.shared.main_window.load(Ordering::SeqCst)
            && self.shared.recording_shortcut.swap(false, Ordering::SeqCst)
        {
            self.register_hotkeys();
        }
        if key == self.focused {
            return;
        }
        let before = std::mem::replace(&mut self.focused, key);
        self.retarget(before);
        self.retarget(key);
    }

    /// Start fading `key` toward the alpha its focus and the peek call for.
    fn retarget(&mut self, key: isize) {
        let Some((transparency, focus)) = self
            .tracked
            .get(&key)
            .map(|tracked| (tracked.look.transparency, tracked.focus))
        else {
            return;
        };
        let goal = self.alpha_goal(key, transparency, focus);
        if let Some(tracked) = self.tracked.get_mut(&key) {
            if tracked.goal != goal {
                tracked.goal = goal;
                self.arm_fade();
            }
        }
    }

    fn retarget_all(&mut self) {
        let keys: Vec<isize> = self.tracked.keys().copied().collect();
        for key in keys {
            self.retarget(key);
        }
    }

    fn arm_fade(&mut self) {
        if self.fading {
            return;
        }
        let Some(host) = self.host() else {
            return;
        };
        self.fading = true;
        unsafe {
            let _ = SetTimer(Some(host), FADE_TIMER, FADE_MS, None);
        }
    }

    /// Move every fading window a step toward its goal. Big gaps close fast and the last few
    /// steps are small, so the fade eases out in about a tenth of a second.
    fn fade_step(&mut self) {
        let mut moving = false;
        for (key, tracked) in &mut self.tracked {
            if tracked.alpha == tracked.goal {
                continue;
            }
            let gap = tracked.goal as i16 - tracked.alpha as i16;
            let step = (gap.abs() / 3).max(8).min(gap.abs());
            let alpha = (tracked.alpha as i16 + step * gap.signum()) as u8;
            if target::set_alpha(target::hwnd_of(*key), alpha, &tracked.saved).is_ok() {
                tracked.alpha = alpha;
            } else {
                tracked.goal = tracked.alpha;
            }
            moving |= tracked.alpha != tracked.goal;
        }
        if !moving {
            self.fading = false;
            if let Some(host) = self.host() {
                unsafe {
                    let _ = KillTimer(Some(host), FADE_TIMER);
                }
            }
        }
    }

    /// Show every frosted app solid until the peek key is let go.
    fn start_peek(&mut self, combo: Combo) {
        if self.peeking.is_some() {
            return;
        }
        let Some(host) = self.host() else {
            return;
        };
        self.peeking = Some(combo);
        self.retarget_all();
        self.update_depth();
        unsafe {
            let _ = SetTimer(Some(host), PEEK_TIMER, PEEK_MS, None);
        }
    }

    fn check_peek(&mut self) {
        let Some(combo) = self.peeking else {
            return;
        };
        if combo.key_down() {
            return;
        }
        self.peeking = None;
        if let Some(host) = self.host() {
            unsafe {
                let _ = KillTimer(Some(host), PEEK_TIMER);
            }
        }
        self.retarget_all();
        self.update_depth();
    }

    /// Read settings.json again: register the shortcuts and start or stop watching for
    /// auto-pause.
    fn apply_settings(&mut self) {
        self.settings = rules::load_settings();
        if let Some(note) = rules::take_recovery_note() {
            self.shared.set_status(note);
        }
        self.shared
            .settings_generation
            .fetch_add(1, Ordering::SeqCst);
        self.register_hotkeys();
        if let Some(host) = self.host() {
            unsafe {
                if self.settings.auto_pause.any() {
                    let _ = SetTimer(Some(host), CONDITIONS_TIMER, CONDITIONS_MS, None);
                } else {
                    let _ = KillTimer(Some(host), CONDITIONS_TIMER);
                }
            }
        }
        self.check_conditions();
        self.depth.configure(&mut self.glass, self.settings.depth);
        self.update_depth();
    }

    fn register_hotkeys(&mut self) {
        let Some(host) = self.host() else {
            return;
        };
        for action in HotkeyAction::ALL {
            hotkey::unregister(host, action as i32);
        }
        self.combos.clear();
        let mut problems = Vec::new();
        // While the window records a new shortcut the keys must reach it, not run an action.
        let recording = self.shared.recording_shortcut.load(Ordering::SeqCst);
        if self.settings.hotkeys.enabled && !recording {
            for action in HotkeyAction::ALL {
                match Combo::parse(self.settings.hotkeys.get(action)) {
                    Ok(Some(combo)) if combo.register(host, action as i32) => {
                        self.combos.push((action, combo));
                    }
                    Ok(Some(_)) => {
                        problems.push((action, "Another app already uses these keys.".into()))
                    }
                    Ok(None) => {}
                    Err(err) => problems.push((action, err)),
                }
            }
        }
        self.shared.set_hotkey_problems(problems);
    }

    fn on_hotkey(&mut self, id: usize) {
        let Some(action) = HotkeyAction::from_id(id) else {
            return;
        };
        match action {
            HotkeyAction::Pause => {
                let Some(mut store) = self.rules_to_edit() else {
                    return;
                };
                store.paused = !store.paused;
                self.save_and_reload(&store);
            }
            HotkeyAction::FrostFront => {
                let Some(process) = front_process() else {
                    return;
                };
                let Some(mut store) = self.rules_to_edit() else {
                    return;
                };
                store.toggle_app(&process, Look::default());
                self.save_and_reload(&store);
            }
            HotkeyAction::Peek => {
                if let Some(&(_, combo)) = self.combos.iter().find(|(known, _)| *known == action) {
                    self.start_peek(combo);
                }
            }
            HotkeyAction::MoreGlass | HotkeyAction::LessGlass => {
                let Some(process) = front_process() else {
                    return;
                };
                let Some(mut store) = self.rules_to_edit() else {
                    return;
                };
                let Some(rule) = store.rule_mut(&process).filter(|rule| rule.enabled) else {
                    return;
                };
                let now = rule.look.transparency;
                rule.look.transparency = mapping::clamp_transparency(match action {
                    HotkeyAction::MoreGlass => now.saturating_add(GLASS_STEP),
                    _ => now.saturating_sub(GLASS_STEP),
                });
                if rule.look.transparency != now {
                    self.save_and_reload(&store);
                }
            }
        }
    }

    /// Pause or resume when battery saver, Do not disturb, or the schedule says so. A reason
    /// has to hold for [`CONDITION_HOLD`] before it pauses, so a moment of Do not disturb does
    /// not take the glass off and put it back. Resuming happens at once.
    fn check_conditions(&mut self) {
        let auto = &self.settings.auto_pause;
        let battery = (auto.battery_saver && system::battery_saver())
            .then(|| "Battery saver is on".to_string());
        // Windows turns on Do not disturb for full-screen windows, and the window picker covers
        // every screen. So while a Blurman window is in front, what was read before it came
        // forward stands: the picker does not start a pause, and clicking into Blurman during a
        // real Do not disturb does not lift one.
        let own_front = system::foreground_root().is_some_and(target::is_own);
        if !auto.quiet {
            self.quiet_seen = None;
        } else if !own_front {
            self.quiet_seen = system::quiet_reason().map(|reason| {
                let mut text = reason.to_string();
                text[..1].make_ascii_uppercase();
                text
            });
        }
        let quiet = self.quiet_seen.clone();
        let scheduled = (auto.schedule && auto.in_schedule(system::local_minutes())).then(|| {
            format!(
                "It is between {} and {}",
                auto.from.trim(),
                auto.until.trim()
            )
        });
        let reason = battery.or(quiet).or(scheduled);
        if reason == self.auto_reason {
            self.pending_reason = None;
            return;
        }
        if let Some(text) = &reason {
            let held = match &self.pending_reason {
                Some((pending, since)) if pending == text => since.elapsed() >= CONDITION_HOLD,
                _ => {
                    self.pending_reason = Some((text.clone(), Instant::now()));
                    false
                }
            };
            if !held {
                return;
            }
        }
        self.pending_reason = None;
        self.auto_reason = reason.clone();
        self.shared.set_auto_paused(reason);
        self.reconcile();
        self.shared.sync_tray();
    }

    /// The theme, accent, or power state changed.
    fn environment_changed(&mut self) {
        if self.glass.refresh_colors() {
            let keys: Vec<isize> = self
                .tracked
                .iter()
                .filter(|(_, tracked)| {
                    let finish = &tracked.look.finish;
                    finish.tint_source != TintSource::Custom || finish.adapts()
                })
                .map(|(key, _)| *key)
                .collect();
            for key in keys {
                let Engine {
                    glass,
                    tracked,
                    shared,
                    ..
                } = self;
                if let Some(tracked) = tracked.get_mut(&key) {
                    if let Err(err) = tracked.pane.set_look(glass, &tracked.look) {
                        shared.set_status(format!("{}: {err}", tracked.process));
                    }
                }
            }
        }
        if self.settings.auto_pause.any() {
            self.check_conditions();
        }
    }

    /// Put the newly focused window's glass behind it with no DWM queries. The settle timer
    /// fixes size afterward. Querying frames here is what left a sharp frame on screen.
    /// Restack depth of field's glass under the front windows, or hide it while paused or
    /// peeking.
    fn update_depth(&mut self) {
        if !self.depth.on() {
            return;
        }
        let active = !self.paused() && self.peeking.is_none();
        self.depth.update(&mut self.glass, active);
    }

    fn arm_depth(&mut self) {
        let Some(host) = self.host() else {
            return;
        };
        self.depth_armed = true;
        unsafe {
            let _ = SetTimer(Some(host), DEPTH_TIMER, DEPTH_MS, None);
        }
    }

    fn depth_timer(&mut self) {
        if self.depth_armed {
            self.depth_armed = false;
            if let Some(host) = self.host() {
                unsafe {
                    let _ = KillTimer(Some(host), DEPTH_TIMER);
                }
            }
        }
        self.update_depth();
    }

    fn stack_foreground(&mut self, hwnd: HWND) {
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        let target = if root.0.is_null() { hwnd } else { root };
        let key = target.0 as isize;
        if let Some(tracked) = self.tracked.get_mut(&key) {
            tracked.pane.stack_under(target);
        }
    }

    /// Put every glass pane back under its window, using the window's live frame.
    /// Fullscreen is left to move events and the scan. Checking it here drops the effect during
    /// the focus animation, and the blur only comes back on the next scan.
    fn follow_changed(&mut self) {
        let keys: Vec<isize> = self.tracked.keys().copied().collect();
        for key in keys {
            let window = target::hwnd_of(key);
            if let Some(tracked) = self.tracked.get_mut(&key) {
                tracked.follow(window);
            }
        }
    }

    /// Schedule the second restack. SetTimer resets an armed timer, so a burst of focus changes
    /// settles once, after the last one.
    fn arm_settle(&mut self) {
        let hwnd = target::hwnd_of(self.shared.host.load(Ordering::SeqCst));
        if hwnd.0.is_null() {
            return;
        }
        self.settle_armed = true;
        unsafe {
            let _ = SetTimer(Some(hwnd), SETTLE_TIMER, SETTLE_MS, None);
        }
    }

    fn settle(&mut self) {
        if self.settle_armed {
            self.settle_armed = false;
            let hwnd = target::hwnd_of(self.shared.host.load(Ordering::SeqCst));
            if !hwnd.0.is_null() {
                unsafe {
                    let _ = KillTimer(Some(hwnd), SETTLE_TIMER);
                }
            }
        }
        self.follow_changed();
        self.update_depth();
    }

    /// Put a window back the way it was before Blurman touched it. An app that is not
    /// responding cannot be changed, so its original style is kept and tried again on later
    /// scans. Forgetting it would leave the window faded, and the next attach would take that
    /// faded look for the original.
    fn put_back(&mut self, saved: PersistedWindow) {
        if !target::window_alive(saved.hwnd, saved.pid, saved.process_start) {
            return;
        }
        if !target::restore_alpha(target::hwnd_of(saved.hwnd), &saved.saved_style()) {
            self.prior.insert(saved.hwnd, saved);
        }
    }

    fn drop_tracked(&mut self, hwnd: isize) {
        if let Some(tracked) = self.tracked.remove(&hwnd) {
            let saved = PersistedWindow::new(
                hwnd,
                tracked.pid,
                tracked.process_start,
                tracked.process,
                &tracked.saved,
            );
            // Only a window that was plain before: one with its own alpha is read again.
            if !tracked.saved.was_layered {
                self.let_go.insert(hwnd, saved.clone());
            }
            self.put_back(saved);
            tracked.pane.close();
        }
    }

    fn drop_early(&mut self, hwnd: isize) {
        if let Some(EarlyFade { saved, .. }) = self.early.remove(&hwnd) {
            self.put_back(saved);
        }
    }

    fn restore_all(&mut self) {
        self.depth.close();
        let keys: Vec<isize> = self.tracked.keys().copied().collect();
        for hwnd in keys {
            self.drop_tracked(hwnd);
        }
        let keys: Vec<isize> = self.early.keys().copied().collect();
        for hwnd in keys {
            self.drop_early(hwnd);
        }
        for saved in std::mem::take(&mut self.prior).into_values() {
            self.put_back(saved);
        }
        self.persist(true);
    }

    /// Record original styles so a crash can be undone on the next start. Writes only on change.
    /// `immediate` is for restore and shutdown. Other updates wait briefly so a burst is one write.
    fn persist(&mut self, immediate: bool) {
        let mut windows: Vec<PersistedWindow> = self
            .tracked
            .iter()
            .map(|(hwnd, tracked)| {
                PersistedWindow::new(
                    *hwnd,
                    tracked.pid,
                    tracked.process_start,
                    tracked.process.clone(),
                    &tracked.saved,
                )
            })
            .chain(self.early.values().map(|early| early.saved.clone()))
            .chain(self.prior.values().cloned())
            .collect();
        windows.sort_by_key(|window| window.hwnd);
        if windows == self.persisted {
            self.pending_state = None;
            self.disarm_persist();
            return;
        }
        if immediate {
            self.write_state(windows);
            return;
        }
        self.pending_state = Some(windows);
        self.arm_persist();
    }

    fn write_state(&mut self, windows: Vec<PersistedWindow>) {
        self.pending_state = None;
        self.disarm_persist();
        if windows != self.persisted && rules::save_state(&windows).is_ok() {
            self.persisted = windows;
        }
    }

    fn arm_persist(&mut self) {
        if self.persist_armed {
            return;
        }
        let hwnd = target::hwnd_of(self.shared.host.load(Ordering::SeqCst));
        if hwnd.0.is_null() {
            if let Some(windows) = self.pending_state.take() {
                if windows != self.persisted && rules::save_state(&windows).is_ok() {
                    self.persisted = windows;
                }
            }
            return;
        }
        self.persist_armed = true;
        unsafe {
            let _ = SetTimer(Some(hwnd), PERSIST_TIMER, PERSIST_MS, None);
        }
    }

    fn disarm_persist(&mut self) {
        if !self.persist_armed {
            return;
        }
        self.persist_armed = false;
        let hwnd = target::hwnd_of(self.shared.host.load(Ordering::SeqCst));
        if !hwnd.0.is_null() {
            unsafe {
                let _ = KillTimer(Some(hwnd), PERSIST_TIMER);
            }
        }
    }

    fn flush_persist(&mut self) {
        self.disarm_persist();
        let Some(windows) = self.pending_state.take() else {
            return;
        };
        if windows != self.persisted && rules::save_state(&windows).is_ok() {
            self.persisted = windows;
        }
    }
}

/// Bring a tracked window up to date with its rule. `goal` is the alpha its rule and focus call
/// for; a change snaps there, so a slider drag is not slowed by the focus fade.
fn apply_values(
    tracked: &mut Tracked,
    hwnd: HWND,
    look: &Look,
    focus: FocusLook,
    goal: u8,
    glass: &mut GlassSession,
    shared: &Shared,
) {
    tracked.focus = focus;
    tracked.look.transparency = look.transparency;
    if tracked.goal != goal {
        match target::set_alpha(hwnd, goal, &tracked.saved) {
            Ok(()) => {
                tracked.alpha = goal;
                tracked.goal = goal;
            }
            Err(err) => shared.set_status(format!("{}: {err}", tracked.process)),
        }
    }
    if tracked.look != *look {
        match tracked.pane.set_look(glass, look) {
            Ok(()) => tracked.look = *look,
            Err(err) => shared.set_status(format!("{}: {err}", tracked.process)),
        }
    }
    if let Some(warning) = glass.take_warning() {
        shared.set_status(warning);
    }
    shared.fallback.store(glass.fallback(), Ordering::SeqCst);
}

/// Debug builds only: with BLURMAN_UI_DRY set, the window shows its rules but no window is
/// touched, so screenshots can be taken while another Blurman frosts the same apps.
fn dry_run() -> bool {
    #[cfg(debug_assertions)]
    {
        static DRY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *DRY.get_or_init(|| std::env::var_os("BLURMAN_UI_DRY").is_some())
    }
    #[cfg(not(debug_assertions))]
    false
}

/// The app in front, if it is a real app window: not Blurman, and not the desktop, the taskbar,
/// or Start, which would otherwise get a rule for a shell process.
fn front_process() -> Option<String> {
    let hwnd = system::foreground_root()?;
    if !is_app_window(hwnd) {
        return None;
    }
    target::process_name(target::pid_of(hwnd))
}

/// A window of another app that Blurman could frost. The shell's own full-screen surfaces, like
/// Start and Search, are titled windows too, so they are named here.
fn is_app_window(hwnd: HWND) -> bool {
    !target::is_own(hwnd)
        && target::is_frostable(hwnd)
        && target::class_name(hwnd) != "Windows.UI.Core.CoreWindow"
}

fn install_hooks() -> Vec<HWINEVENTHOOK> {
    // Focus moving to the Blurman window counts too, so a window shown solid while focused
    // frosts again when you click into Blurman.
    let ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, false),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, true),
        (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE, true),
        (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE, true),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, true),
    ];
    ranges
        .iter()
        .map(|&(first, last, skip_own)| unsafe {
            let flags = if skip_own {
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS
            } else {
                WINEVENT_OUTOFCONTEXT
            };
            SetWinEventHook(first, last, None, Some(on_win_event), 0, 0, flags)
        })
        .filter(|hook| !hook.is_invalid())
        .collect()
}

unsafe extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }
    if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    queue_event(event, hwnd.0 as isize);
}

fn create_host() -> Result<HWND, String> {
    let instance = unsafe { GetModuleHandleW(None) }.map_err(|err| err.to_string())?;
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(host_proc),
        hInstance: instance.into(),
        lpszClassName: host_class(),
        ..Default::default()
    };
    let host = unsafe {
        RegisterClassExW(&class);
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            host_class(),
            host_class(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(HINSTANCE(instance.0)),
            None,
        )
    }
    .map_err(|err| format!("Could not create the Blurman host window: {err}"))?;
    // A Blurman run as administrator still hears `blurman pause` and a second launch from a
    // normal terminal: Windows drops messages from a lower level unless they are let through.
    // These only say "read your files again" or "show the window".
    for message in [msg_reload(), msg_show(), msg_tweak(), msg_settings()] {
        unsafe {
            let _ = ChangeWindowMessageFilterEx(host, message, MSGFLT_ALLOW, None);
        }
    }
    Ok(host)
}

/// Theme, accent, and power changes are sent straight here rather than posted. Post them back to
/// the loop, where the engine is not already busy.
unsafe extern "system" fn host_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(
        msg,
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED | WM_POWERBROADCAST
    ) {
        let _ = PostMessageW(Some(hwnd), msg_environment(), WPARAM(0), LPARAM(0));
    }
    // Windows is ending Blurman: an update of the app, or signing out or shutting down. It may
    // end the process as soon as this returns, so the apps go back now.
    if msg == WM_ENDSESSION && wparam.0 != 0 {
        end_session();
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Put every app back before Windows ends the process, and stop the engine so nothing is
/// frosted again in the moments before it does. Then close Blurman: an update waits for the app
/// to go, ending it only after half a minute.
fn end_session() {
    SESSION_ENDING.with(|ending| ending.set(true));
    let restored = ENGINE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return false;
        };
        if let Some(mut engine) = slot.take() {
            engine.restore_all();
        }
        true
    });
    if !restored {
        // The message came in the middle of the engine's own work. Put the apps back from the
        // record a crash is undone from.
        restore_leftovers();
    }
    SHARED.with(|slot| {
        if let Some(shared) = slot.borrow().as_ref() {
            shared.exit_app();
        }
    });
}
