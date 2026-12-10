//! The window: what it keeps, what changes it, and the frame every page sits in (the titlebar and
//! the sidebar, with what Blurman is doing at its top). It also keeps the tray icon up to date and
//! does what is picked from its menu.

use super::tray::{self, Item};
use super::widgets::{self, glyph};
use super::{icon_files, Event};
use crate::ipc;
use crate::mapping::{self, BlurStyle, FocusLook, Look, Rgb, TintSource};
use crate::rules::{self, HotkeyAction, Preset, Rule, Settings, Store};
use crate::shared::{Shared, Tweak};
use crate::target::{self, AppGroup};
use blurman_ui::app_window as ui;
use blurman_ui::components::BtnKind;
use blurman_ui::text_input::{self, Changed, Submitted, TextInput};
use blurman_ui::{drive, window_placement, BackdropMode, Palette};
use gpui::prelude::FluentBuilder;
use gpui::{
    div, img, px, AnyElement, App, AppContext, ClickEvent, Context, CursorStyle, Div,
    Entity, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Task, TitlebarOptions,
    WeakEntity, Window, WindowBounds, WindowControlArea, WindowOptions,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The titlebar's icon: the small variant (no window bar) reads better there.
const ICON_PNG: &[u8] = include_bytes!("../../assets/icon-small-32.png");
/// How often the app list is read again.
const RESCAN: Duration = Duration::from_secs(1);
/// How long a slider rests before its rule is written to disk.
const SAVE_AFTER: Duration = Duration::from_millis(600);
/// How long a short message stays at the bottom of the window.
const TOAST_FOR: Duration = Duration::from_secs(5);
/// The window's size when it first opens, where the screen has room for it.
const OPEN_SIZE: (f32, f32) = (1180.0, 780.0);
const MIN_SIZE: (f32, f32) = (760.0, 540.0);
/// Below this width the sidebar is a rail of icons, which leaves the editor room for its rows.
const COMPACT_BELOW: f32 = 900.0;
/// Below this width beside the sidebar, the Apps page shows the list or the editor, not both.
const ONE_PANE_BELOW: f32 = 820.0;
const TITLEBAR_HEIGHT: f32 = 44.0;
const SIDEBAR_WIDTH: f32 = 244.0;
const RAIL_WIDTH: f32 = 56.0;

pub(super) const THEMES: [(&str, &str); 3] = [("windows", "System"), ("light", "Light"), ("dark", "Dark")];
pub(super) const ACCENTS: [(&str, &str); 3] = [("blue", "Blue"), ("mauve", "Mauve"), ("lavender", "Lavender")];
pub(super) const BACKDROPS: [(&str, &str); 3] = [("frosted", "Frosted Glass"), ("subtle", "Subtle"), ("solid", "Solid")];
pub(super) const TINTS: [TintSource; 3] = [TintSource::Custom, TintSource::Theme, TintSource::Accent];
pub(super) const FOCUSES: [FocusLook; 3] = [FocusLook::Same, FocusLook::Lighter, FocusLook::Solid];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Page {
    Home,
    Apps,
    Presets,
    Shortcuts,
    AutoPause,
    Settings,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::Apps => "Apps",
            Page::Presets => "Presets",
            Page::Shortcuts => "Shortcuts",
            Page::AutoPause => "Auto-pause",
            Page::Settings => "Settings",
        }
    }

    /// Its Segoe Fluent Icons glyph.
    fn glyph(self) -> char {
        match self {
            Page::Home => '\u{E80F}',
            Page::Apps => '\u{E71D}',
            Page::Presets => '\u{E734}',
            Page::Shortcuts => '\u{E765}',
            Page::AutoPause => '\u{E708}',
            Page::Settings => '\u{E713}',
        }
    }
}

/// One row of the app list: from a rule, an open app, or both.
pub(super) struct Entry {
    pub(super) process: String,
    /// The name the app gives itself, or its exe's.
    pub(super) name: String,
    pub(super) subtitle: String,
    pub(super) path: Option<String>,
    /// Some(on) when the app has a rule.
    pub(super) enabled: Option<bool>,
    pub(super) elevated: bool,
}

/// A name being asked for: renaming the preset at an index, or saving the look as a preset.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Naming {
    Rename(usize),
    Save,
}

/// The dialog over the window, if any.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Dialog {
    DeleteAll,
    Name(Naming),
    Tint,
}

#[derive(Clone, Debug)]
pub(super) enum Message {
    Page(Page),
    /// The Apps page with this app picked.
    OpenApp(String),
    /// Frost an app and stay where you are.
    FrostHere(String),
    /// The selected app's look on this app, or on every other frosted app.
    CopyLook(Option<String>),
    /// Put back what was just removed.
    Undo,
    /// The app search, from Ctrl+K or Ctrl+F.
    FocusSearch,
    /// Depth of field on or off, and its blur and dim.
    Depth(bool),
    DepthBlur(i32),
    DepthDim(i32),
    Export,
    Import,
    /// A back-up file was written, or could not be.
    Exported(Result<String, String>),
    /// A file picked to restore from.
    ImportFrom(std::path::PathBuf),
    PickWindow,
    /// Back to the app list, where the window is too narrow to show it beside the editor.
    Back,
    RestorePresets,
    Select(String),
    Enabled(String, bool),
    Frost(String),
    Style(BlurStyle),
    Transparency(i32),
    Blur(i32),
    Preset(usize),
    TintSource(usize),
    TintAmount(i32),
    AskTint,
    TintSwatch(Rgb),
    Saturation(i32),
    Milk(i32),
    AdaptLight(bool),
    Contrast(i32),
    Grain(i32),
    Focus(usize),
    AddOnly,
    RemoveOnly(usize),
    AddSkip,
    RemoveSkip(usize),
    Save,
    DeleteRule,
    TogglePause,
    ApplyPreset(usize),
    AskName(Naming),
    DeletePreset(usize),
    /// The dialog closed: with its main button (true), or Cancel.
    Dialog(bool),
    UseShortcuts(bool),
    Record(HotkeyAction),
    ClearShortcut(HotkeyAction),
    BatterySaver(bool),
    Quiet(bool),
    Schedule(bool),
    Theme(usize),
    Accent(usize),
    Backdrop(usize),
    Compact(bool),
    Startup(bool),
    Tray(bool),
    OpenStore,
    OpenFolder,
    AskDeleteAll,
    ToastDone,
    /// A drop-down or menu opened (by its id), or none.
    Menu(Option<&'static str>),
    OpenSource,
}

/// What a page's controls call: a message for the window, as a click, a switch, a slider or a pick
/// sends it.
#[derive(Clone)]
pub(super) struct On(WeakEntity<Shell>);

impl On {
    pub(super) fn send(&self, message: Message, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |shell, cx| shell.update(message, window, cx));
    }

    pub(super) fn click(&self, message: Message) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.clone();
        move |_, window, cx| on.send(message.clone(), window, cx)
    }

    pub(super) fn bool(&self, make: impl Fn(bool) -> Message + 'static) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let on = self.clone();
        move |value, window, cx| on.send(make(value), window, cx)
    }

    pub(super) fn int(&self, make: impl Fn(i32) -> Message + 'static) -> impl Fn(i32, &mut Window, &mut App) + 'static {
        let on = self.clone();
        move |value, window, cx| on.send(make(value), window, cx)
    }

    pub(super) fn index(&self, make: impl Fn(usize) -> Message + 'static) -> impl Fn(usize, &mut Window, &mut App) + 'static {
        let on = self.clone();
        move |value, window, cx| on.send(make(value), window, cx)
    }

    /// For a drop-down or menu with this id: whether it is open.
    pub(super) fn menu(&self, id: &'static str) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let on = self.clone();
        move |open, window, cx| on.send(Message::Menu(open.then_some(id)), window, cx)
    }
}

/// The text fields the pages have.
pub(super) struct Inputs {
    pub(super) search: Entity<TextInput>,
    pub(super) only: Entity<TextInput>,
    pub(super) skip: Entity<TextInput>,
    pub(super) name: Entity<TextInput>,
    pub(super) tint: Entity<TextInput>,
    pub(super) from: Entity<TextInput>,
    pub(super) until: Entity<TextInput>,
}

/// What the tray icon shows, as it was last given.
#[derive(PartialEq)]
struct TrayState {
    shown: bool,
    paused: bool,
    tip: String,
    menu: Vec<Item>,
}

pub struct Shell {
    pub(super) shared: Arc<Shared>,
    pub(super) store: Store,
    pub(super) settings: Settings,
    /// The settings as they are on disk, to save only real changes.
    pub(super) settings_on_disk: Settings,
    pub(super) startup: bool,
    /// Started at sign-in: lives in the tray whatever the setting says.
    launched_at_startup: bool,
    pub(super) groups: Vec<AppGroup>,
    /// Each exe's icon at 48 px, by path; None when it has none.
    pub(super) icons: HashMap<String, Option<Arc<gpui::Image>>>,
    /// Each exe's own name for itself, by path.
    names: HashMap<String, Option<String>>,
    app_icon: Arc<gpui::Image>,
    pub(super) search: String,
    pub(super) selected: Option<String>,
    pub(super) page: Page,
    seen_generation: u64,
    seen_settings: u64,
    /// A slider moved and its rule is not on disk yet.
    unsaved: bool,
    pub(super) dialog: Option<Dialog>,
    /// The drop-down or menu that is open.
    pub(super) menu: Option<&'static str>,
    /// The tint being picked in its dialog.
    pub(super) tint_draft: Rgb,
    /// The shortcut being recorded.
    pub(super) recording: Option<HotkeyAction>,
    /// A schedule time is still being typed, not yet a whole time.
    pub(super) typing_time: bool,
    toast: Option<Toast>,
    /// How wide the page beside the sidebar is, for pages that lay out in columns.
    pub(super) content_width: f32,
    pub(super) inputs: Inputs,
    focus: FocusHandle,
    hwnd: isize,
    shown_once: bool,
    backdrop: BackdropMode,
    /// The window's place as last saved.
    placement: Option<SavedPlacement>,
    last_scan: Instant,
    tray: Option<TrayState>,
    _save: Option<Task<()>>,
    _toast: Option<Task<()>>,
}

/// Run the app until Exit, or until the window closes while Blurman does not keep to the tray.
pub fn run(shared: Arc<Shared>, startup: bool) -> Result<(), String> {
    let (events, inbox) = mpsc::channel::<Event>();
    let failed = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));
    let failure = failed.clone();
    gpui_platform::application().run(move |cx| {
        text_input::bind_keys(cx);
        if let Some(hwnd) = tray::start(events) {
            shared.ui_window.store(hwnd, Ordering::SeqCst);
        }
        let backdrop = super::backdrop(&rules::load_settings().appearance);
        let size = gpui::size(px(OPEN_SIZE.0), px(OPEN_SIZE.1));
        let (display_id, bounds) = window_placement::centered_window_bounds(size, cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Blurman".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_background: backdrop.window_background(),
                display_id,
                // Shown once it is placed, or not at all for a start at sign-in.
                show: false,
                focus: false,
                window_min_size: Some(gpui::size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Blurman");
                let view = cx.new(|cx| Shell::new(shared, startup, backdrop, window, cx));
                let closing = view.clone();
                window.on_window_should_close(cx, move |window, cx| {
                    closing.update(cx, |shell, cx| shell.closing(window, cx))
                });
                drive::attach(&view, window, cx);
                // What the tray icon and the other threads send, every 30 ms, and the app list
                // read again every second.
                let shell = view.clone();
                window
                    .spawn(cx, async move |cx| loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(30))
                            .await;
                        let Ok(got) = cx.update(|_, _| inbox.try_iter().collect::<Vec<Event>>())
                        else {
                            continue;
                        };
                        let _ = cx.update(|window, cx| {
                            shell.update(cx, |shell, cx| shell.events(got, window, cx))
                        });
                    })
                    .detach();
                view
            },
        );
        cx.spawn(async move |cx| match opened.await {
            Ok(window) => {
                let _ = window.update(cx, |shell, window, cx| {
                    shell.hwnd = hwnd_of(window);
                    shell.shared.main_window.store(shell.hwnd, Ordering::SeqCst);
                    if !shell.launched_at_startup {
                        shell.show(window, cx);
                    }
                    shell.sync_tray();
                });
            }
            Err(err) => {
                *failure.borrow_mut() = Some(err.to_string());
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    tray::remove();
    let failure = failed.borrow_mut().take();
    match failure {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn hwnd_of(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

impl Shell {
    fn new(
        shared: Arc<Shared>,
        startup: bool,
        backdrop: BackdropMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = rules::load_settings();
        let input = |placeholder: &str, cx: &mut Context<Self>| cx.new(|cx| TextInput::new(placeholder, cx));
        let inputs = Inputs {
            search: input("Search apps", cx),
            only: input("Title contains…", cx),
            skip: input("Title contains…", cx),
            name: input("Name", cx),
            tint: input("#1a2b3c", cx),
            from: input("22:00", cx),
            until: input("07:00", cx),
        };
        inputs.from.update(cx, |i, cx| i.set_text(&settings.auto_pause.from, cx));
        inputs.until.update(cx, |i, cx| i.set_text(&settings.auto_pause.until, cx));
        cx.subscribe_in(&inputs.search, window, |shell, input, _: &Changed, _, cx| {
            shell.search = input.read(cx).text().to_string();
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&inputs.only, window, |shell, _, _: &Submitted, window, cx| {
            shell.update(Message::AddOnly, window, cx)
        })
        .detach();
        cx.subscribe_in(&inputs.skip, window, |shell, _, _: &Submitted, window, cx| {
            shell.update(Message::AddSkip, window, cx)
        })
        .detach();
        cx.subscribe_in(&inputs.name, window, |shell, _, _: &Submitted, window, cx| {
            shell.update(Message::Dialog(true), window, cx)
        })
        .detach();
        cx.subscribe_in(&inputs.tint, window, |shell, input, _: &Changed, _, cx| {
            if let Some(color) = Rgb::parse(input.read(cx).text().trim()) {
                shell.tint_draft = color;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&inputs.tint, window, |shell, _, _: &Submitted, window, cx| {
            shell.update(Message::Dialog(true), window, cx)
        })
        .detach();
        cx.subscribe_in(&inputs.from, window, |shell, input, _: &Changed, _, cx| {
            let text = input.read(cx).text().trim().to_string();
            shell.time_typed(text, true, cx);
        })
        .detach();
        cx.subscribe_in(&inputs.until, window, |shell, input, _: &Changed, _, cx| {
            let text = input.read(cx).text().trim().to_string();
            shell.time_typed(text, false, cx);
        })
        .detach();
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        let mut shell = Self {
            seen_generation: shared.rules_generation.load(Ordering::SeqCst),
            seen_settings: shared.settings_generation.load(Ordering::SeqCst),
            shared,
            store: rules::load(),
            settings_on_disk: settings.clone(),
            settings,
            startup: crate::autostart::is_enabled(),
            launched_at_startup: startup,
            groups: Vec::new(),
            icons: HashMap::new(),
            names: HashMap::new(),
            app_icon: Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, ICON_PNG.to_vec())),
            search: String::new(),
            selected: None,
            page: Page::Home,
            unsaved: false,
            dialog: None,
            menu: None,
            tint_draft: Rgb(0, 0, 0),
            recording: None,
            typing_time: false,
            toast: None,
            content_width: 900.0,
            inputs,
            focus: cx.focus_handle(),
            hwnd: 0,
            shown_once: false,
            backdrop,
            placement: saved_placement(),
            last_scan: Instant::now(),
            tray: None,
            _save: None,
            _toast: None,
        };
        shell.debug_start();
        shell.rescan();
        shell
    }

    /// What the tray icon and the other threads sent, and once a second, the app list.
    fn events(&mut self, got: Vec<Event>, window: &mut Window, cx: &mut Context<Self>) {
        for event in got {
            match event {
                Event::Open => self.show(window, cx),
                Event::Changed => self.sync_from_disk(),
                Event::Exit => return self.exit(window, cx),
                Event::Menu(key) => self.tray_menu(&key, window, cx),
            }
        }
        if self.last_scan.elapsed() >= RESCAN {
            self.last_scan = Instant::now();
            self.tick(window, cx);
        }
        self.sync_tray();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rescan();
        self.sync_from_disk();
        if let Some(text) = self.shared.notice.take() {
            self.notify(text, window, cx);
        }
        // Another window came in front mid-recording: the effect thread took its shortcuts
        // back, so the recorder stops waiting for keys.
        if self.recording.is_some() && !self.shared.recording_shortcut.load(Ordering::SeqCst) {
            self.recording = None;
        }
        if let Some(process) = self.shared.picked.take() {
            self.flush_drafts(window, cx);
            self.page = Page::Apps;
            self.selected = Some(process);
        }
        self.watch_placement();
        cx.notify();
    }

    /// Do what `message` asks.
    pub(super) fn update(&mut self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        // A pick closes the drop-down it came from.
        if !matches!(message, Message::Menu(_)) {
            self.menu = None;
        }
        match message {
            Message::Page(page) => {
                self.flush_drafts(window, cx);
                self.stop_recording();
                // A time left half typed goes back to the one that is saved.
                self.reset_times(cx);
                self.page = page;
            }
            Message::OpenApp(process) => {
                self.flush_drafts(window, cx);
                self.stop_recording();
                self.reset_times(cx);
                self.page = Page::Apps;
                self.selected = Some(process);
            }
            Message::FrostHere(process) => {
                if self.store.rule(&process).is_none() {
                    self.store.toggle_app(&process, Look::default());
                    self.publish(window, cx);
                    let name = self.display_name(&process);
                    self.notify(format!("{name} is frosted"), window, cx);
                }
            }
            Message::CopyLook(target) => {
                if let Some(look) = self.selected_rule().map(|rule| rule.look) {
                    let selected = self.selected.clone().unwrap_or_default();
                    let mut count = 0;
                    for rule in &mut self.store.rules {
                        let wanted = match &target {
                            Some(process) => rule.process.eq_ignore_ascii_case(process),
                            None => rule.enabled && !rule.process.eq_ignore_ascii_case(&selected),
                        };
                        if wanted && rule.look != look {
                            rule.look = look;
                            count += 1;
                        }
                    }
                    if count > 0 {
                        self.publish(window, cx);
                    }
                    let text = match (count, &target) {
                        (0, _) => "They already look like this".to_string(),
                        (_, Some(process)) => format!("{} now looks like {}", self.display_name(process), self.display_name(&selected)),
                        (1, None) => "1 more app now looks like this".to_string(),
                        (many, None) => format!("{many} more apps now look like this"),
                    };
                    self.notify(text, window, cx);
                }
            }
            Message::Undo => {
                if let Some(undo) = self.toast.take().and_then(|toast| toast.undo) {
                    match undo {
                        Undo::Rule(rule) => {
                            let process = rule.process.clone();
                            self.store.upsert(rule);
                            self.publish(window, cx);
                            self.selected = Some(process);
                        }
                        Undo::Preset(index, preset) => {
                            let index = index.min(self.settings.presets.len());
                            self.settings.presets.insert(index, preset);
                            self.save_settings(window, cx);
                        }
                    }
                }
            }
            Message::FocusSearch => {
                if self.page != Page::Apps {
                    self.flush_drafts(window, cx);
                    self.stop_recording();
                    self.page = Page::Apps;
                }
                let input = self.inputs.search.clone();
                let handle = input.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
            Message::Export => self.export(window, cx),
            Message::Import => self.import(window, cx),
            Message::Exported(result) => match result {
                Ok(text) | Err(text) => self.notify(text, window, cx),
            },
            Message::ImportFrom(path) => {
                let text = self.import_from(&path);
                self.notify(text, window, cx);
            }
            Message::Back => {
                self.flush_drafts(window, cx);
                self.selected = None;
            }
            Message::RestorePresets => {
                let missing = self.settings.missing_presets();
                if !missing.is_empty() {
                    let count = missing.len();
                    self.settings.presets.extend(missing);
                    self.save_settings(window, cx);
                    self.notify(
                        if count == 1 {
                            "Added 1 built-in preset".to_string()
                        } else {
                            format!("Added {count} built-in presets")
                        },
                        window,
                        cx,
                    );
                }
            }
            // Blurman steps aside first, so it is not in the way of the window to click. The
            // picker brings it back.
            Message::PickWindow => {
                window.minimize_window();
                crate::picker::start(self.shared.clone());
            }
            Message::Select(process) => {
                if self.selected.as_deref() != Some(process.as_str()) {
                    self.flush_drafts(window, cx);
                    self.selected = Some(process);
                }
            }
            Message::Enabled(process, on) => {
                if let Some(rule) = self.store.rule_mut(&process) {
                    if rule.enabled != on {
                        rule.enabled = on;
                        self.publish(window, cx);
                    }
                }
            }
            Message::Frost(process) => {
                self.store.toggle_app(&process, Look::default());
                self.selected = Some(process);
                self.publish(window, cx);
            }
            Message::Style(style) => self.change_look(window, cx, |look| look.style = style),
            Message::Transparency(value) => {
                let value = clamp(value, mapping::TRANSPARENCY_MIN, mapping::TRANSPARENCY_MAX);
                self.change_look(window, cx, |look| look.transparency = value);
            }
            Message::Blur(value) => {
                let value = clamp(value, mapping::BLUR_MIN, mapping::BLUR_MAX);
                self.change_look(window, cx, |look| look.blur = value);
            }
            Message::Preset(index) | Message::ApplyPreset(index) => {
                if let Some(preset) = self.settings.presets.get(index) {
                    let (name, look) = (preset.name.clone(), preset.look);
                    self.change_look(window, cx, |current| *current = look);
                    if let Some(process) = self.selected.clone() {
                        self.notify(format!("{process} now uses {name}"), window, cx);
                    }
                }
            }
            Message::TintSource(index) => {
                self.change_look(window, cx, |look| look.finish.tint_source = TINTS[index.min(2)]);
            }
            Message::TintAmount(value) => {
                let value = clamp(value, 0, mapping::TINT_MAX);
                self.change_look(window, cx, |look| look.finish.tint_amount = value);
            }
            Message::AskTint => {
                if let Some(tint) = self.selected_rule().map(|rule| rule.look.finish.tint) {
                    self.tint_draft = tint;
                    self.inputs.tint.update(cx, |i, cx| i.set_text(&tint.hex(), cx));
                    self.dialog = Some(Dialog::Tint);
                    let input = self.inputs.tint.clone();
                    let handle = input.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
                }
            }
            Message::TintSwatch(color) => {
                self.tint_draft = color;
                self.inputs.tint.update(cx, |i, cx| i.set_text(&color.hex(), cx));
            }
            Message::Saturation(value) => {
                let value = clamp(value, mapping::SATURATION_MIN, mapping::SATURATION_MAX);
                self.change_look(window, cx, |look| look.finish.saturation = value);
            }
            Message::Milk(value) => {
                let value = clamp(value, 0, mapping::MILK_MAX);
                self.change_look(window, cx, |look| look.finish.milk = value);
            }
            Message::AdaptLight(on) => {
                self.change_look(window, cx, |look| look.finish.adapt_light = on);
            }
            Message::Contrast(value) => {
                let value = clamp(value, 0, mapping::CONTRAST_MAX);
                self.change_look(window, cx, |look| look.finish.contrast = value);
            }
            Message::Grain(value) => {
                let value = clamp(value, 0, mapping::GRAIN_MAX);
                self.change_look(window, cx, |look| look.finish.grain = value);
            }
            Message::Focus(index) => {
                self.edit_rule(window, cx, |rule| rule.focus = FOCUSES[index.min(2)]);
            }
            // Several titles can go in at once: "YouTube | Netflix".
            Message::AddOnly => {
                let titles = take_titles(&self.inputs.only, cx);
                if !titles.is_empty() {
                    self.edit_rule(window, cx, |rule| rule.only_titles.extend(titles));
                }
            }
            Message::RemoveOnly(index) => self.edit_rule(window, cx, |rule| {
                if index < rule.only_titles.len() {
                    rule.only_titles.remove(index);
                }
            }),
            Message::AddSkip => {
                let titles = take_titles(&self.inputs.skip, cx);
                if !titles.is_empty() {
                    self.edit_rule(window, cx, |rule| rule.skip_titles.extend(titles));
                }
            }
            Message::RemoveSkip(index) => self.edit_rule(window, cx, |rule| {
                if index < rule.skip_titles.len() {
                    rule.skip_titles.remove(index);
                }
            }),
            Message::Save => {
                if self.unsaved {
                    self.publish(window, cx);
                }
            }
            Message::DeleteRule => {
                if let Some(process) = self.selected.clone() {
                    if let Some(rule) = self.store.rule(&process).cloned() {
                        self.store
                            .rules
                            .retain(|rule| !rule.process.eq_ignore_ascii_case(&process));
                        self.publish(window, cx);
                        let name = self.display_name(&process);
                        self.notify_undo(format!("{name} is back to normal"), Undo::Rule(rule), window, cx);
                    }
                }
            }
            Message::TogglePause => {
                self.store.paused = !self.store.paused;
                self.publish(window, cx);
            }
            Message::AskName(naming) => {
                let name = match &naming {
                    Naming::Rename(index) => self
                        .settings
                        .presets
                        .get(*index)
                        .map(|preset| preset.name.clone())
                        .unwrap_or_default(),
                    Naming::Save => String::new(),
                };
                self.inputs.name.update(cx, |i, cx| i.set_text(&name, cx));
                self.dialog = Some(Dialog::Name(naming));
                let input = self.inputs.name.clone();
                let handle = input.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
            Message::DeletePreset(index) => {
                if index < self.settings.presets.len() {
                    let preset = self.settings.presets.remove(index);
                    self.save_settings(window, cx);
                    let text = format!("Deleted {}", preset.name);
                    self.notify_undo(text, Undo::Preset(index, preset), window, cx);
                }
            }
            Message::AskDeleteAll => self.dialog = Some(Dialog::DeleteAll),
            Message::Dialog(confirmed) => {
                if let Some(dialog) = self.dialog.take() {
                    window.focus(&self.focus, cx);
                    if confirmed {
                        self.dialog_done(dialog, window, cx);
                    }
                }
            }
            Message::UseShortcuts(on) => {
                self.stop_recording();
                self.settings.hotkeys.enabled = on;
                self.save_settings(window, cx);
            }
            Message::Record(action) => {
                if self.recording == Some(action) {
                    self.stop_recording();
                } else {
                    self.recording = Some(action);
                    // The effect thread lets its shortcuts go, so the keys reach the window.
                    self.shared.recording_shortcut.store(true, Ordering::SeqCst);
                    ipc::signal(ipc::msg_settings());
                    window.focus(&self.focus, cx);
                }
            }
            Message::ClearShortcut(action) => {
                self.stop_recording();
                self.settings.hotkeys.set(action, String::new());
                self.save_settings(window, cx);
            }
            Message::BatterySaver(on) => {
                self.settings.auto_pause.battery_saver = on;
                self.save_settings(window, cx);
            }
            Message::Quiet(on) => {
                self.settings.auto_pause.quiet = on;
                self.save_settings(window, cx);
            }
            Message::Schedule(on) => {
                self.settings.auto_pause.schedule = on;
                self.save_settings(window, cx);
            }
            Message::Theme(index) => {
                self.settings.appearance.theme = THEMES[index.min(2)].0.into();
                self.save_settings(window, cx);
            }
            Message::Accent(index) => {
                self.settings.appearance.accent = ACCENTS[index.min(2)].0.into();
                self.save_settings(window, cx);
            }
            Message::Backdrop(index) => {
                self.settings.appearance.window = BACKDROPS[index.min(2)].0.into();
                self.save_settings(window, cx);
            }
            Message::Compact(on) => {
                self.settings.appearance.compact_sidebar = on;
                self.save_settings(window, cx);
            }
            Message::Startup(on) => {
                if let Err(err) = crate::autostart::set_enabled(on) {
                    self.notify(err, window, cx);
                }
                self.startup = crate::autostart::is_enabled();
            }
            Message::Tray(on) => {
                self.settings.close_to_tray = on;
                self.save_settings(window, cx);
            }
            Message::Depth(on) => {
                self.settings.depth.on = on;
                self.save_settings(window, cx);
            }
            Message::DepthBlur(value) => {
                self.settings.depth.blur = value.clamp(mapping::BLUR_MIN as i32, DEPTH_BLUR_MAX as i32) as u8;
                self.save_settings(window, cx);
            }
            Message::DepthDim(value) => {
                self.settings.depth.dim = value.clamp(0, rules::DEPTH_DIM_MAX as i32) as u8;
                self.save_settings(window, cx);
            }
            Message::OpenStore => crate::system::open(crate::package::STORE_URL),
            Message::OpenSource => crate::system::open("https://github.com/ruxnlabs/blurman"),
            Message::OpenFolder => {
                let _ = std::process::Command::new("explorer")
                    .arg(rules::app_dir_on_disk())
                    .spawn();
            }
            Message::ToastDone => self.toast = None,
            Message::Menu(open) => self.menu = open,
        }
        self.sync_tray();
        cx.notify();
    }

    /// The dialog's main button was pressed.
    fn dialog_done(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        match dialog {
            Dialog::DeleteAll => {
                self.store.rules.clear();
                self.publish(window, cx);
            }
            Dialog::Tint => {
                let tint = Rgb::parse(self.inputs.tint.read(cx).text().trim()).unwrap_or(self.tint_draft);
                self.change_look(window, cx, |look| {
                    look.finish.tint = tint;
                    look.finish.tint_source = TintSource::Custom;
                });
            }
            Dialog::Name(naming) => {
                let name = self.inputs.name.read(cx).text().trim().to_string();
                if name.is_empty() {
                    return;
                }
                match naming {
                    Naming::Rename(index) => {
                        let old = self.settings.presets.get(index).map(|preset| preset.name.clone());
                        if let Some(old) = old {
                            match self.settings.rename_preset(&old, &name) {
                                rules::Renamed::Done => self.save_settings(window, cx),
                                rules::Renamed::Taken => self.notify(
                                    "Another preset already has that name".to_string(),
                                    window,
                                    cx,
                                ),
                                rules::Renamed::Kept => {}
                            }
                        }
                    }
                    Naming::Save => {
                        if let Some(look) = self.selected_rule().map(|rule| rule.look) {
                            self.settings.save_preset(Preset {
                                name: name.clone(),
                                look,
                            });
                            self.save_settings(window, cx);
                            self.notify(format!("Saved as {name}"), window, cx);
                        }
                    }
                }
            }
        }
    }

    /// A schedule time typed: saved once it reads as a whole time; until then the last one stays.
    fn time_typed(&mut self, text: String, from: bool, cx: &mut Context<Self>) {
        let saved = if from {
            &self.settings.auto_pause.from
        } else {
            &self.settings.auto_pause.until
        };
        if *saved == text {
            self.typing_time = !self.times_whole(cx);
            return cx.notify();
        }
        if rules::whole_clock(&text) {
            if from {
                self.settings.auto_pause.from = text;
            } else {
                self.settings.auto_pause.until = text;
            }
            let _ = self.save_settings_quietly();
        }
        self.typing_time = !self.times_whole(cx);
        cx.notify();
    }

    fn times_whole(&self, cx: &App) -> bool {
        rules::whole_clock(self.inputs.from.read(cx).text().trim())
            && rules::whole_clock(self.inputs.until.read(cx).text().trim())
    }

    /// The time fields back to the saved times.
    fn reset_times(&mut self, cx: &mut Context<Self>) {
        let (from, until) = (
            self.settings.auto_pause.from.clone(),
            self.settings.auto_pause.until.clone(),
        );
        if self.inputs.from.read(cx).text() != from {
            self.inputs.from.update(cx, |i, cx| i.set_text(&from, cx));
        }
        if self.inputs.until.read(cx).text() != until {
            self.inputs.until.update(cx, |i, cx| i.set_text(&until, cx));
        }
        self.typing_time = false;
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.is_none() {
            let mods = event.keystroke.modifiers;
            if mods.control && !mods.alt && matches!(event.keystroke.key.as_str(), "k" | "f") {
                self.update(Message::FocusSearch, window, cx);
                cx.stop_propagation();
                return;
            }
            if event.keystroke.key == "escape" {
                if self.dialog.is_some() {
                    self.update(Message::Dialog(false), window, cx);
                } else if self.menu.is_some() {
                    self.update(Message::Menu(None), window, cx);
                }
            }
            return;
        }
        let mods = event.keystroke.modifiers;
        self.recorded(super::last_key(), mods.control, mods.alt, mods.shift, mods.platform, window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    /// A key pressed while recording `self.recording`. Esc keeps the old shortcut, Backspace or
    /// Delete alone turns it off, and anything that is not yet a shortcut (a lone modifier, a key
    /// without Ctrl, Alt or Win) is waited past. Number pad digits stay number pad keys.
    #[allow(clippy::too_many_arguments)]
    fn recorded(
        &mut self,
        vk: u32,
        ctrl: bool,
        alt: bool,
        shift: bool,
        win: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(action) = self.recording else {
            return;
        };
        const ESCAPE: u32 = 0x1b;
        const BACK: u32 = 0x08;
        const DELETE: u32 = 0x2e;
        let modified = ctrl || alt || shift || win;
        let combo = match vk {
            ESCAPE => return self.stop_recording(),
            BACK | DELETE if !modified => String::new(),
            _ => match crate::hotkey::recorded(vk, ctrl, alt, shift, win) {
                Some(combo) => combo,
                None => return,
            },
        };
        let taken = HotkeyAction::ALL.into_iter().find(|other| {
            *other != action
                && !combo.is_empty()
                && self.settings.hotkeys.get(*other).eq_ignore_ascii_case(&combo)
        });
        self.stop_recording();
        match taken {
            Some(other) => self.notify(
                format!("{combo} is already used for {}", other.label()),
                window,
                cx,
            ),
            None => {
                self.settings.hotkeys.set(action, combo);
                self.save_settings(window, cx);
            }
        }
    }

    /// The window on screen and in front: where it was last time on a first showing.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = !self.shown_once;
        self.shown_once = true;
        let hwnd = self.hwnd;
        let placement = self.placement.as_ref().and_then(|saved| saved.on_a_monitor());
        // After this update: showing the window has Windows call into GPUI's window at once, which
        // it can't take while the window is being updated.
        cx.defer_in(window, move |_, window, _| {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                IsIconic, SetForegroundWindow, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE,
                SWP_NOZORDER, SW_RESTORE, SW_SHOW, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE,
            };
            let handle = HWND(hwnd as *mut _);
            // A test run: where it was asked, behind whatever has the focus.
            if let Some((x, y)) = test_position() {
                unsafe {
                    let _ = SetWindowPos(handle, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                    let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
                }
                return;
            }
            let mut maximized = false;
            if first {
                match placement {
                    Some(saved) => unsafe {
                        let _ = SetWindowPos(handle, None, saved.x, saved.y, saved.width, saved.height, SWP_NOZORDER | SWP_NOACTIVATE);
                        maximized = saved.maximized;
                    },
                    None => window_placement::place_window_centered_on_cursor_monitor(window, OPEN_SIZE.0, OPEN_SIZE.1),
                }
            }
            unsafe {
                let command = if maximized {
                    SW_SHOWMAXIMIZED
                } else if IsIconic(handle).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                };
                let _ = ShowWindow(handle, command);
                let _ = SetForegroundWindow(handle);
            }
            window.activate_window();
        });
        cx.notify();
    }

    /// The window was asked to close: to the tray, or Blurman ends.
    fn closing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.keeps_to_tray() && !self.shared.exiting.load(Ordering::SeqCst) {
            self.flush_drafts(window, cx);
            self.save_now();
            self.stop_recording();
            if self.hwnd != 0 {
                use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                unsafe {
                    let _ = ShowWindow(windows::Win32::Foundation::HWND(self.hwnd as *mut _), SW_HIDE);
                }
            }
            return false;
        }
        self.exit(window, cx);
        false
    }

    /// Close Blurman: what is unsaved is saved, and the app ends.
    fn exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shared.exiting.store(true, Ordering::SeqCst);
        self.flush_drafts(window, cx);
        self.save_now();
        self.stop_recording();
        self.watch_placement();
        let _ = self.shared.main_window.compare_exchange(self.hwnd, 0, Ordering::SeqCst, Ordering::SeqCst);
        tray::remove();
        cx.quit();
    }

    /// A rule whose slider has not settled yet is written now.
    fn save_now(&mut self) {
        if self.unsaved {
            self.unsaved = false;
            self.store.normalize();
            if rules::save(&self.store).is_ok() {
                ipc::signal(ipc::msg_reload());
            }
        }
    }

    fn keeps_to_tray(&self) -> bool {
        self.launched_at_startup || self.settings.close_to_tray
    }

    // -----------------------------------------------------------------------------------------
    // The tray icon.

    fn tooltip(&self) -> String {
        let frosted = self.store.rules.iter().filter(|rule| rule.enabled).count();
        match (self.store.paused, frosted) {
            (true, _) => "Blurman: paused".to_string(),
            (false, 0) => "Blurman".to_string(),
            (false, 1) => "Blurman: 1 app frosted".to_string(),
            (false, many) => format!("Blurman: {many} apps frosted"),
        }
    }

    fn tray_items(&self) -> Vec<Item> {
        let mut items = vec![
            Item::action("open", "Open Blurman"),
            Item::action("pause", if self.store.paused { "Resume" } else { "Pause all" }),
            Item::action("front", "Frost or unfrost the last app"),
            Item::checked("depth".to_string(), "Depth of field", self.settings.depth.on),
        ];
        if !self.store.rules.is_empty() {
            items.push(Item::Submenu(
                "Apps".into(),
                self.store
                    .rules
                    .iter()
                    .map(|rule| Item::checked(format!("rule:{}", rule.process), &rule.process, rule.enabled))
                    .collect(),
            ));
        }
        items.push(Item::Separator);
        items.push(Item::action("exit", "Exit"));
        items
    }

    /// The icon as the rules and settings say: shown while Blurman keeps to the tray.
    fn sync_tray(&mut self) {
        let wanted = TrayState {
            shown: self.keeps_to_tray(),
            paused: self.store.paused,
            tip: self.tooltip(),
            menu: self.tray_items(),
        };
        if self.tray.as_ref() == Some(&wanted) {
            return;
        }
        let files = icon_files();
        let file = if wanted.paused { &files.paused } else { &files.tray };
        tray::show(wanted.shown.then_some(file.as_str()), &wanted.tip);
        tray::set_menu(wanted.menu.clone());
        self.tray = Some(wanted);
    }

    fn tray_menu(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "open" => self.show(window, cx),
            "pause" => self.update(Message::TogglePause, window, cx),
            "front" => self.frost_last_app(window, cx),
            "depth" => self.update(Message::Depth(!self.settings.depth.on), window, cx),
            "exit" => self.exit(window, cx),
            other => {
                if let Some(process) = other.strip_prefix("rule:") {
                    let on = self.store.rule(process).map(|rule| rule.enabled);
                    if let Some(on) = on {
                        self.update(Message::Enabled(process.to_string(), !on), window, cx);
                    }
                }
            }
        }
    }

    /// Opening the menu takes focus from the app you were using, so this acts on the app the
    /// effect thread saw last instead of the window in front.
    fn frost_last_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;
        let hwnd = target::hwnd_of(self.shared.last_app.load(Ordering::SeqCst));
        if hwnd.0.is_null() || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return;
        }
        let Some(process) = target::process_name(target::pid_of(hwnd)) else {
            return;
        };
        self.store.toggle_app(&process, Look::default());
        self.publish(window, cx);
        cx.notify();
    }

    // -----------------------------------------------------------------------------------------
    // State.

    fn rescan(&mut self) {
        self.groups = target::list_groups();
        // BLURMAN_UI_SHOW (debug builds, for screenshots): of the apps open now and not ruled,
        // list only these, so pictures show none of the programs of whoever takes them.
        if cfg!(debug_assertions) {
            if let Ok(show) = std::env::var("BLURMAN_UI_SHOW") {
                let show: Vec<String> = show
                    .split(',')
                    .map(|name| mapping::normalize_process(name.trim()))
                    .collect();
                let store = &self.store;
                self.groups.retain(|group| {
                    store.rule(&group.process).is_some()
                        || show.contains(&mapping::normalize_process(&group.process))
                });
            }
        }
        for group in &self.groups {
            if let Some(path) = &group.path {
                if !self.icons.contains_key(path) {
                    self.icons.insert(path.clone(), icon_image(path));
                }
                if !self.names.contains_key(path) {
                    self.names.insert(path.clone(), crate::icons::exe_name(path));
                }
            }
        }
    }

    /// Pick up rule and settings changes made from the tray, a shortcut or the command line.
    /// Only files that read cleanly replace what the window has.
    fn sync_from_disk(&mut self) {
        let generation = self.shared.rules_generation.load(Ordering::SeqCst);
        if generation != self.seen_generation && !self.unsaved {
            if let Ok(store) = rules::read() {
                self.store = store;
                self.seen_generation = generation;
            }
        }
        let settings = self.shared.settings_generation.load(Ordering::SeqCst);
        if settings != self.seen_settings {
            if let Some(loaded) = rules::read_settings() {
                self.settings = loaded.clone();
                self.settings_on_disk = loaded;
                self.seen_settings = settings;
            }
        }
    }

    pub(super) fn notify(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.toast = Some(Toast { text, undo: None });
        self._toast = Some(self.after(TOAST_FOR, Message::ToastDone, window, cx));
    }

    /// A short message with Undo, for a while longer than one without.
    fn notify_undo(&mut self, text: String, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.toast = Some(Toast { text, undo: Some(undo) });
        self._toast = Some(self.after(TOAST_FOR * 2, Message::ToastDone, window, cx));
    }

    /// `message` for the window once `delay` has passed (dropping the task forgets it).
    fn after(&self, delay: Duration, message: Message, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let on = On(cx.entity().downgrade());
        window.spawn(cx, async move |cx| {
            cx.background_executor().timer(delay).await;
            let _ = cx.update(|window, cx| on.send(message, window, cx));
        })
    }

    /// Change the selected app's look, show it on its windows now, and save once it rests.
    fn change_look(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut Look)) {
        let Some(process) = self.selected.clone() else {
            return;
        };
        let Some(rule) = self.store.rule_mut(&process) else {
            return;
        };
        let before = rule.look;
        change(&mut rule.look);
        if rule.look == before {
            return;
        }
        self.shared.push_tweak(Tweak {
            process: rule.process.clone(),
            look: rule.look,
        });
        ipc::signal(ipc::msg_tweak());
        self.unsaved = true;
        self._save = Some(self.after(SAVE_AFTER, Message::Save, window, cx));
    }

    /// Change something of the selected app's rule other than its look, and save it now.
    fn edit_rule(&mut self, window: &mut Window, cx: &mut Context<Self>, change: impl FnOnce(&mut Rule)) {
        let Some(process) = self.selected.clone() else {
            return;
        };
        if let Some(rule) = self.store.rule_mut(&process) {
            change(rule);
            self.publish(window, cx);
        }
    }

    /// Titles still being typed are added when you move to another app or page.
    fn flush_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let only = take_titles(&self.inputs.only, cx);
        let skip = take_titles(&self.inputs.skip, cx);
        if only.is_empty() && skip.is_empty() {
            return;
        }
        self.edit_rule(window, cx, |rule| {
            rule.only_titles.extend(only);
            rule.skip_titles.extend(skip);
        });
    }

    /// Write the rules and have the effect thread reload them.
    pub(super) fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unsaved = false;
        self.store.normalize();
        if let Err(err) = rules::save(&self.store) {
            self.notify(format!("Could not save rules: {err}"), window, cx);
            return;
        }
        ipc::signal(ipc::msg_reload());
    }

    /// Save the settings if they changed. A schedule time still being typed keeps the last one
    /// that read as a time.
    pub(super) fn save_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.save_settings_quietly() {
            self.notify(format!("Could not save settings: {err}"), window, cx);
        }
    }

    fn save_settings_quietly(&mut self) -> Result<(), String> {
        let last = self.settings_on_disk.auto_pause.clone();
        let mut to_save = self.settings.clone();
        to_save.auto_pause.keep_times_that_read(&last);
        if to_save == self.settings_on_disk {
            return Ok(());
        }
        rules::save_settings(&to_save)?;
        self.settings_on_disk = to_save;
        ipc::signal(ipc::msg_settings());
        Ok(())
    }

    fn stop_recording(&mut self) {
        if self.recording.take().is_some() {
            // The effect thread registers the shortcuts again, unless it already has.
            if self.shared.recording_shortcut.swap(false, Ordering::SeqCst) {
                ipc::signal(ipc::msg_settings());
            }
        }
    }

    pub(super) fn selected_rule(&self) -> Option<&Rule> {
        self.selected.as_ref().and_then(|process| self.store.rule(process))
    }

    /// Whether the window is dark: its theme setting, or Windows' app mode.
    pub(super) fn dark(&self) -> bool {
        match self.settings.appearance.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => crate::system::system_colors().dark,
        }
    }

    pub(super) fn group(&self, process: &str) -> Option<&AppGroup> {
        self.groups
            .iter()
            .find(|group| group.process.eq_ignore_ascii_case(process))
    }

    pub(super) fn icon_of(&self, path: Option<&String>) -> Option<Arc<gpui::Image>> {
        path.and_then(|path| self.icons.get(path)).cloned().flatten()
    }

    /// The app's own name ("Google Chrome") while it is open, else its exe's ("chrome.exe").
    pub(super) fn display_name(&self, process: &str) -> String {
        self.group(process)
            .and_then(|group| group.path.as_ref())
            .and_then(|path| self.names.get(path).cloned().flatten())
            .unwrap_or_else(|| process.to_string())
    }

    /// The icon of an app by its exe's name, while it is open.
    pub(super) fn icon_for(&self, process: &str) -> Option<Arc<gpui::Image>> {
        self.icon_of(self.group(process).and_then(|group| group.path.as_ref()))
    }

    /// Write the rules and presets to a file the user picks.
    fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bundle = rules::Bundle {
            rules: self.store.rules.clone(),
            presets: self.settings.presets.clone(),
        };
        let folder = std::env::var_os("USERPROFILE")
            .map(|home| std::path::PathBuf::from(home).join("Documents"))
            .filter(|folder| folder.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&folder, Some("Blurman rules.json"));
        let on = On(cx.entity().downgrade());
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(path))) = picked.await else {
                    return;
                };
                let result = serde_json::to_string_pretty(&bundle)
                    .map_err(|err| err.to_string())
                    .and_then(|text| std::fs::write(&path, text).map_err(|err| err.to_string()))
                    .map(|_| {
                        format!(
                            "Saved {} rules and {} presets",
                            bundle.rules.len(),
                            bundle.presets.len()
                        )
                    })
                    .map_err(|err| format!("Could not save: {err}"));
                let _ = cx.update(|window, cx| on.send(Message::Exported(result), window, cx));
            })
            .detach();
    }

    /// Ask for a file saved by Back up (or `blurman export`) to add its rules and presets.
    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Restore".into()),
        });
        let on = On(cx.entity().downgrade());
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(paths))) = picked.await else {
                    return;
                };
                if let Some(path) = paths.into_iter().next() {
                    let _ = cx.update(|window, cx| on.send(Message::ImportFrom(path), window, cx));
                }
            })
            .detach();
    }

    /// Add a back-up's rules and presets: a rule or preset with the same name is replaced.
    fn import_from(&mut self, path: &std::path::Path) -> String {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) => return format!("Could not read it: {err}"),
        };
        let bundle = match rules::parse_import(&text) {
            Ok(imported) => imported.bundle,
            Err(_) => return "That file is not a Blurman back-up".to_string(),
        };
        let (rule_count, preset_count) = (bundle.rules.len(), bundle.presets.len());
        for rule in bundle.rules {
            self.store.upsert(rule);
        }
        for preset in bundle.presets {
            self.settings.save_preset(preset);
        }
        self.unsaved = false;
        self.store.normalize();
        if let Err(err) = rules::save(&self.store) {
            return format!("Could not save rules: {err}");
        }
        ipc::signal(ipc::msg_reload());
        if let Err(err) = self.save_settings_quietly() {
            return format!("Could not save presets: {err}");
        }
        format!("Added {rule_count} rules and {preset_count} presets")
    }

    /// Frosted apps, apps whose rule is off, and everything else that is open, each matching the
    /// search.
    pub(super) fn entries(&self) -> [Vec<Entry>; 3] {
        let needle = self.search.trim().to_lowercase();
        let matches = |process: &str, title: &str| {
            needle.is_empty()
                || process.to_lowercase().contains(&needle)
                || self.display_name(process).to_lowercase().contains(&needle)
                || title.to_lowercase().contains(&needle)
        };
        let mut lists: [Vec<Entry>; 3] = Default::default();
        for rule in &self.store.rules {
            let group = self.group(&rule.process);
            let title = group.map(|group| group.sample_title.as_str()).unwrap_or("");
            if !matches(&rule.process, title) {
                continue;
            }
            lists[if rule.enabled { 0 } else { 1 }].push(Entry {
                name: self.display_name(&rule.process),
                process: rule.process.clone(),
                subtitle: subtitle(group),
                path: group.and_then(|group| group.path.clone()),
                enabled: Some(rule.enabled),
                elevated: group.is_some_and(|group| group.elevated),
            });
        }
        for group in &self.groups {
            if self.store.rule(&group.process).is_some() || !matches(&group.process, &group.sample_title) {
                continue;
            }
            lists[2].push(Entry {
                name: self.display_name(&group.process),
                process: group.process.clone(),
                subtitle: subtitle(Some(group)),
                path: group.path.clone(),
                enabled: None,
                elevated: group.elevated,
            });
        }
        lists
    }

    /// Debug builds can open straight onto a screen, for checking it and for the README's
    /// pictures: BLURMAN_UI_PAGE and BLURMAN_UI_SELECT (an app, on the Apps page).
    fn debug_start(&mut self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        if let Some(page) = var("BLURMAN_UI_PAGE") {
            self.page = match page.as_str() {
                "presets" => Page::Presets,
                "shortcuts" => Page::Shortcuts,
                "auto-pause" => Page::AutoPause,
                "settings" => Page::Settings,
                "apps" => Page::Apps,
                _ => Page::Home,
            };
        }
        if let Some(process) = var("BLURMAN_UI_SELECT") {
            self.selected = Some(mapping::normalize_process(&process));
            self.page = Page::Apps;
        }
    }

    /// Save the window's place when it has moved (while it is on screen and not minimized).
    fn watch_placement(&mut self) {
        if let Some(now) = current_placement(self.hwnd) {
            if self.placement.as_ref() != Some(&now) {
                save_placement(&now);
                self.placement = Some(now);
            }
        }
    }
}

/// A slider's value as one of the look's whole numbers, in its range.
fn clamp(value: i32, min: u8, max: u8) -> u8 {
    value.clamp(min as i32, max as i32) as u8
}

/// The titles typed in a field, which is emptied.
fn take_titles(input: &Entity<TextInput>, cx: &mut Context<Shell>) -> Vec<String> {
    let text = input.read(cx).text().to_string();
    if text.trim().is_empty() {
        return Vec::new();
    }
    input.update(cx, |i, cx| i.set_text("", cx));
    rules::split_titles(&text)
}

/// What a list row says under an app's name: its windows, or that it is not running. With
/// BLURMAN_UI_REDACT (debug builds, for screenshots), window titles are left out.
pub(super) fn subtitle(group: Option<&AppGroup>) -> String {
    let redact = cfg!(debug_assertions) && std::env::var_os("BLURMAN_UI_REDACT").is_some();
    match group {
        Some(group) if redact && group.windows > 1 => format!("{} windows", group.windows),
        Some(_) if redact => "1 window".to_string(),
        Some(group) if group.windows > 1 => format!("{} windows · {}", group.windows, group.sample_title),
        Some(group) => group.sample_title.clone(),
        None => "Not running".to_string(),
    }
}

/// The exe's icon at 48 px, for an image.
fn icon_image(path: &str) -> Option<Arc<gpui::Image>> {
    let icon = crate::icons::exe_icon(path, 48)?;
    let pixels = image::RgbaImage::from_raw(icon.size, icon.size, icon.rgba)?;
    let mut bytes = Vec::new();
    pixels
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .ok()?;
    Some(Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes)))
}

/// Where a debug build's test run puts the window (`BLURMAN_UI_AT=x,y`, the top-left corner in
/// screen pixels), shown without taking the focus, so test runs stay on a screen of their own.
fn test_position() -> Option<(i32, i32)> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let at = std::env::var("BLURMAN_UI_AT").ok()?;
    let (x, y) = at.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

// ---------------------------------------------------------------------------------------------
// The frame: titlebar, sidebar, page, dialog and toast.

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drive::begin_frame();
        let backdrop = super::backdrop(&self.settings.appearance);
        if backdrop != self.backdrop {
            self.backdrop = backdrop;
            window.set_background_appearance(backdrop.window_background());
        }
        let p = super::palette(&self.settings.appearance, window.appearance());
        let on = On(cx.entity().downgrade());
        let width = f32::from(window.viewport_size().width);
        let narrow = width < COMPACT_BELOW;
        let compact = self.settings.appearance.compact_sidebar || narrow;
        let side_width = if compact { RAIL_WIDTH } else { SIDEBAR_WIDTH };
        let one_pane = width - side_width < ONE_PANE_BELOW;
        self.content_width = width - side_width;

        let sidebar = self.sidebar(compact, narrow, &on, &p);
        let bar = self.main_bar(window.is_maximized(), &on, &p, cx);
        let page = match self.page {
            Page::Home => self.home_page(&on, &p),
            Page::Apps => self.apps_page(one_pane, &on, &p, window, cx),
            Page::Presets => self.presets_page(&on, &p),
            Page::Shortcuts => self.shortcuts_page(&on, &p),
            Page::AutoPause => self.auto_pause_page(&on, &p, cx),
            Page::Settings => self.settings_page(&on, &p),
        };
        let content = div()
            .id("page")
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.main_bg)
            .flex()
            .flex_col()
            .child(bar)
            .child(div().flex_1().min_h_0().child(page));

        // No background of its own: the sidebar and the page paint theirs over the backdrop (two
        // translucent layers stacked would hide its blur).
        let mut root = super::with_fallback_fonts(div(), cx)
            .id("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .relative()
            .text_color(p.text)
            .flex()
            .child(sidebar)
            .child(content);
        if let Some(dialog) = self.dialog.clone() {
            root = root.child(self.dialog_view(&dialog, &on, &p, cx));
        }
        if let Some(toast) = &self.toast {
            root = root.child(toast_view(toast, &on, &p));
        }
        // What the frame shows is complete only once everything is laid out, so it is written then.
        root.child(gpui::canvas(|_, _, _| drive::end_frame(), |_, _, _, _| {}).absolute().size_0())
    }
}

impl Shell {
    /// The title bar over the page: the page's name, a strip that moves the window, the page's
    /// tools (the Apps page's search and Pick a window), and the caption buttons flush in the
    /// corner (Windows' hit-test areas, so Snap Layouts work).
    fn main_bar(&self, maximized: bool, on: &On, p: &Palette, cx: &mut Context<Self>) -> Div {
        let title = self.page.title();
        drive::text(title);
        let mut bar = div()
            .w_full()
            .h(px(TITLEBAR_HEIGHT))
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.border)
            .pl(px(18.0))
            .flex()
            .items_center()
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .whitespace_nowrap()
                    .child(title),
            )
            .child(div().flex_1().min_w(px(24.0)).h_full().window_control_area(WindowControlArea::Drag));
        if self.page == Page::Apps {
            bar = bar.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .pr(px(8.0))
                    .child(widgets::field(&self.inputs.search, "Search apps", 240.0, p, cx))
                    .child(widgets::glyph_button(
                        "pick-window",
                        '\u{E7C9}',
                        "Pick a window",
                        BtnKind::Secondary,
                        true,
                        p,
                        on.click(Message::PickWindow),
                    )),
            );
        }
        bar.child(caption_buttons(maximized, p))
    }

    /// The sidebar, Shellman's: level with the title bar, the fold button, the icon and Blurman;
    /// the pages in groups; and at its foot what Blurman is doing, with Pause all or Resume.
    /// Folded (or in a narrow window) it is a rail of icons.
    fn sidebar(&self, compact: bool, narrow: bool, on: &On, p: &Palette) -> AnyElement {
        drive::text("Blurman");
        let mut head = div()
            .w_full()
            .h(px(TITLEBAR_HEIGHT))
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.border)
            .flex()
            .items_center();
        head = if compact { head.justify_center() } else { head.pl(px(12.0)).gap(px(8.0)) };
        // The fold button: a narrow window keeps the rail, so it has none.
        if !narrow {
            let folded = self.settings.appearance.compact_sidebar;
            let press = drive::pressable(
                if folded { "Show the sidebar" } else { "Fold the sidebar" },
                true,
                on.click(Message::Compact(!folded)),
            );
            let hover = p.hover_bg;
            let fg = p.text;
            head = head.child(
                div()
                    .id("sidebar-fold")
                    .size(px(28.0))
                    .flex_shrink_0()
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .text_color(p.subtext)
                    .hover(move |s| s.bg(hover).text_color(fg))
                    .on_click(move |e, w, cx| press(e, w, cx))
                    .child(glyph('\u{E700}', 13.0)),
            );
        }
        if !compact {
            head = head.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .window_control_area(WindowControlArea::Drag)
                    .child(img(self.app_icon.clone()).size(px(16.0)).flex_shrink_0())
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("Blurman"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(5.0))
                            .bg(p.surface0)
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.subtext)
                            .child(env!("CARGO_PKG_VERSION")),
                    ),
            );
        } else if narrow {
            head = head.child(img(self.app_icon.clone()).size(px(16.0)));
        }

        let mut list = div()
            .id("sidebar-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .px(px(if compact { 8.0 } else { 10.0 }))
            .pt(px(4.0))
            .pb(px(10.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        let groups: [(&str, &[Page]); 3] = [
            ("Glass", &[Page::Home, Page::Apps, Page::Presets]),
            ("Control", &[Page::Shortcuts, Page::AutoPause]),
            ("Blurman", &[Page::Settings]),
        ];
        for (title, pages) in groups {
            list = list.child(if compact {
                div().mt(px(6.0)).mb(px(4.0)).mx(px(8.0)).h(px(1.0)).flex_shrink_0().bg(p.border)
            } else {
                div()
                    .flex_shrink_0()
                    .px(px(4.0))
                    .pt(px(10.0))
                    .pb(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(title.to_uppercase())
            });
            for page in pages {
                list = list.child(self.nav_item(*page, compact, on, p));
            }
        }

        div()
            .w(px(if compact { RAIL_WIDTH } else { SIDEBAR_WIDTH }))
            .h_full()
            .flex_shrink_0()
            .bg(p.sidebar_bg)
            .border_r_1()
            .border_color(p.border)
            .flex()
            .flex_col()
            .child(head)
            .child(list)
            // Home says all this in its own card.
            .when(self.page != Page::Home, |d| {
                d.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .p(px(10.0))
                        .border_t_1()
                        .border_color(p.border)
                        .child(self.status(compact, on, p)),
                )
            })
            .into_any_element()
    }

    /// What Blurman is doing right now, with Pause all or Resume. Folded, just the button, and a
    /// mark when there is something to read (a problem, or an auto-pause).
    fn status(&self, compact: bool, on: &On, p: &Palette) -> AnyElement {
        let paused = self.store.paused;
        let auto = self.shared.auto_paused.get();
        let problem = self.shared.status();
        let label = if paused { "Resume" } else { "Pause all" };
        let icon = if paused { '\u{E768}' } else { '\u{E769}' };
        if compact {
            let press = drive::pressable(label, true, on.click(Message::TogglePause));
            let hover = p.hover_bg;
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .when(!problem.is_empty() || auto.is_some(), |d| {
                    d.child(glyph('\u{E7BA}', 15.0).text_color(p.amber))
                })
                .child(
                    div()
                        .id("rail-pause")
                        .size(px(36.0))
                        .rounded(px(9.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(if paused { p.accent } else { p.text })
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .on_click(move |e, w, cx| press(e, w, cx))
                        .child(glyph(icon, 15.0)),
                )
                .into_any_element();
        }
        let frosted = self.store.rules.iter().filter(|rule| rule.enabled).count();
        let resting = paused || auto.is_some();
        let (heading, words) = match (&auto, paused, frosted) {
            (_, true, _) => ("Paused".to_string(), "Every app is back to normal. Your rules are kept.".to_string()),
            (Some(reason), false, _) => ("Auto-paused".to_string(), format!("{reason}. Apps frost again once that ends.")),
            (None, false, 0) => ("Nothing frosted yet".to_string(), "Pick an app on the Apps page to put glass behind it.".to_string()),
            (None, false, 1) => ("Frosting 1 app".to_string(), "New windows of it are faded the moment they open.".to_string()),
            (None, false, many) => (format!("Frosting {many} apps"), "New windows of these apps are faded the moment they open.".to_string()),
        };
        drive::text(&heading);
        let dot = if resting {
            div().size(px(8.0)).flex_shrink_0().rounded_full().border_1().border_color(p.subtext)
        } else {
            div().size(px(8.0)).flex_shrink_0().rounded_full().bg(p.green)
        };
        div()
            .px(px(4.0))
            .py(px(4.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot)
                    .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(heading)),
            )
            .child(ui::caption(&words, p))
            .when(!problem.is_empty(), |d| d.child(widgets::warning(&problem, p)))
            .child(div().flex().child(widgets::glyph_button(
                "status-pause",
                icon,
                label,
                if paused { BtnKind::Primary } else { BtnKind::Secondary },
                true,
                p,
                on.click(Message::TogglePause),
            )))
            .into_any_element()
    }

    /// A page in the sidebar: its icon on a tile and its name, the accent's fill and border while
    /// it is shown.
    fn nav_item(&self, page: Page, compact: bool, on: &On, p: &Palette) -> AnyElement {
        let selected = self.page == page;
        let press = drive::pressable(page.title(), true, on.click(Message::Page(page)));
        let hover = p.hover_bg;
        div()
            .id(SharedString::from(format!("nav-{}", page.title())))
            .flex_shrink_0()
            .w_full()
            .h(px(38.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(if selected { p.accent } else { gpui::rgba(0x00000000) })
            .when(selected, |d| d.bg(p.accent_bg))
            .when(!selected, |d| d.hover(move |s| s.bg(hover)))
            .cursor(CursorStyle::PointingHand)
            .on_click(move |e, w, cx| press(e, w, cx))
            .flex()
            .items_center()
            .gap(px(10.0))
            .map(|d| if compact { d.justify_center() } else { d.px(px(5.0)) })
            .child(
                div()
                    .size(px(26.0))
                    .flex_shrink_0()
                    .rounded(px(7.0))
                    .bg(p.surface0)
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(if selected { p.accent } else { p.subtext })
                    .child(glyph(page.glyph(), 13.0)),
            )
            .when(!compact, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(if selected { p.text } else { p.subtext })
                        .child(page.title()),
                )
            })
            .into_any_element()
    }

    /// The dialog over the window.
    fn dialog_view(&mut self, dialog: &Dialog, on: &On, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let cancel = ui::button("dialog-cancel", "Cancel", BtnKind::Secondary, true, p, on.click(Message::Dialog(false)));
        let main = |label: &str, kind: BtnKind| ui::button("dialog-ok", label, kind, true, p, on.click(Message::Dialog(true)));
        match dialog {
            Dialog::DeleteAll => ui::dialog(
                "Delete every rule?",
                vec![ui::words(
                    "Every app goes back to normal, and Blurman forgets how you frosted them. Your presets stay.",
                    p,
                )],
                vec![cancel, main("Delete all", BtnKind::Danger)],
                p,
            ),
            Dialog::Name(naming) => {
                let (title, button) = match naming {
                    Naming::Rename(_) => ("Rename the preset", "Rename"),
                    Naming::Save => ("Save as a preset", "Save"),
                };
                let field = blurman_ui::text_input::field(&self.inputs.name, "Preset name", p, cx).into_any_element();
                ui::dialog(title, vec![field], vec![cancel, main(button, BtnKind::Primary)], p)
            }
            Dialog::Tint => {
                let draft = self.tint_draft;
                let swatches = TINT_SWATCHES
                    .iter()
                    .enumerate()
                    .map(|(index, color)| {
                        let color = Rgb::parse(color).unwrap_or(Rgb(0, 0, 0));
                        let chosen = color == draft;
                        div()
                            .id(SharedString::from(format!("swatch-{index}")))
                            .size(px(26.0))
                            .rounded(px(7.0))
                            .bg(rgb(color))
                            .border_2()
                            .border_color(if chosen { p.accent } else { p.border })
                            .cursor(CursorStyle::PointingHand)
                            .on_click(on.click(Message::TintSwatch(color)))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>();
                let body = vec![
                    div().flex().flex_wrap().gap(px(8.0)).children(swatches).into_any_element(),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(div().size(px(34.0)).flex_shrink_0().rounded(px(8.0)).border_1().border_color(p.border_strong).bg(rgb(draft)))
                        .child(div().flex_1().child(blurman_ui::text_input::field(&self.inputs.tint, "Tint color", p, cx)))
                        .into_any_element(),
                    ui::caption("Pick a color, or type one like #1a2b3c.", p),
                ];
                ui::dialog("Tint color", body, vec![cancel, main("Use it", BtnKind::Primary)], p)
            }
        }
    }
}

/// Past this, each layer of depth of field blurs so much that the second one adds nothing you
/// can see.
pub(super) const DEPTH_BLUR_MAX: u8 = 60;

/// A short message at the bottom of the window, and what Undo would put back.
pub(super) struct Toast {
    text: String,
    undo: Option<Undo>,
}

pub(super) enum Undo {
    Rule(Rule),
    /// A preset, and where it was in the list.
    Preset(usize, Preset),
}

/// The toast: its words, Undo when it has something to put back, and a close button.
fn toast_view(toast: &Toast, on: &On, p: &Palette) -> AnyElement {
    drive::text(&toast.text);
    let hover = p.hover_bg;
    let close = drive::pressable("Close the message", true, on.click(Message::ToastDone));
    div()
        .absolute()
        .bottom(px(20.0))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .id("toast")
                .occlude()
                .min_w(px(280.0))
                .max_w(px(560.0))
                .h(px(44.0))
                .pl(px(16.0))
                .pr(px(6.0))
                .rounded(px(12.0))
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.border_strong)
                .shadow_lg()
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(div().size(px(7.0)).flex_shrink_0().rounded_full().bg(p.accent))
                .child(div().flex_1().min_w_0().truncate().text_size(px(13.0)).text_color(p.text).child(toast.text.clone()))
                .when(toast.undo.is_some(), |d| {
                    let undo = drive::pressable("Undo", true, on.click(Message::Undo));
                    d.child(
                        div()
                            .id("toast-undo")
                            .h(px(30.0))
                            .px(px(12.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.accent)
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(hover))
                            .on_click(move |e, w, cx| undo(e, w, cx))
                            .child("Undo"),
                    )
                })
                .child(
                    div()
                        .id("toast-close")
                        .size(px(30.0))
                        .rounded(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.subtext)
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .on_click(move |e, w, cx| close(e, w, cx))
                        .child(glyph('\u{E711}', 10.0)),
                ),
        )
        .into_any_element()
}

/// Minimize, maximize and close, 36 px each and flush in the corner (Shellman's).
fn caption_buttons(maximized: bool, p: &Palette) -> Div {
    let caption = |id: &'static str, sign: &'static str, area: WindowControlArea| {
        div()
            .id(id)
            .w(px(36.0))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family("Segoe MDL2 Assets")
            .text_size(px(10.0))
            .text_color(p.subtext)
            .window_control_area(area)
            .child(sign)
    };
    let (hover, fg) = (p.hover_bg, p.text);
    div()
        .h_full()
        .flex()
        .flex_shrink_0()
        .child(caption("caption-min", "\u{E921}", WindowControlArea::Min).hover(move |s| s.bg(hover).text_color(fg)))
        .child(
            caption("caption-max", if maximized { "\u{E923}" } else { "\u{E922}" }, WindowControlArea::Max)
                .hover(move |s| s.bg(hover).text_color(fg)),
        )
        .child(
            caption("caption-close", "\u{E8BB}", WindowControlArea::Close)
                .hover(|s| s.bg(gpui::rgb(0xc42b1c)).text_color(gpui::rgb(0xffffff))),
        )
}

/// The tint dialog's ready colors: greys, then a few soft hues.
const TINT_SWATCHES: [&str; 12] = [
    "#000000", "#181818", "#2b2b2b", "#5a5a5a", "#d8d8d8", "#ffffff", "#1e3a8a", "#0f766e",
    "#166534", "#7c2d12", "#7e22ce", "#9d174d",
];

pub(super) fn rgb(color: Rgb) -> gpui::Rgba {
    gpui::rgb(((color.0 as u32) << 16) | ((color.1 as u32) << 8) | color.2 as u32)
}

// ---------------------------------------------------------------------------------------------
// Where the window was.

/// The window's place, as it is kept on disk between runs (screen pixels).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
struct SavedPlacement {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    maximized: bool,
}

fn placement_path() -> std::path::PathBuf {
    rules::app_dir_on_disk().join("window.json")
}

fn saved_placement() -> Option<SavedPlacement> {
    let text = std::fs::read_to_string(placement_path()).ok()?;
    serde_json::from_str(&text).ok()
}

impl SavedPlacement {
    /// This place, if it is still on a monitor: one unplugged since, or a resolution change,
    /// opens the window centred instead. Pulled back inside the monitor's work area: a window
    /// saved mostly off screen, or on a bigger screen than this one, would open where it cannot
    /// be reached.
    fn on_a_monitor(&self) -> Option<SavedPlacement> {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONULL};
        if self.width < 200 || self.height < 200 {
            return None;
        }
        let bounds = RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.width,
            bottom: self.y + self.height,
        };
        let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL) };
        if monitor.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut placed = *self;
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let work = info.rcWork;
            (placed.x, placed.width) = fit(self.x, self.width, work.left, work.right);
            (placed.y, placed.height) = fit(self.y, self.height, work.top, work.bottom);
        }
        Some(placed)
    }
}

/// One axis of a window, moved and shrunk to lie within `low..high`. A few pixels over the edge
/// are left alone: a snapped window's invisible border sits there.
fn fit(start: i32, size: i32, low: i32, high: i32) -> (i32, i32) {
    const SLACK: i32 = 16;
    let size = size.min(high - low + 2 * SLACK);
    let start = start.clamp(low - SLACK, (high + SLACK - size).max(low - SLACK));
    (start, size)
}

/// Where the window is now, while it is on screen and not minimized. A maximized window keeps
/// the place it goes back to.
fn current_placement(hwnd: isize) -> Option<SavedPlacement> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, IsIconic, IsWindowVisible, SW_SHOWMAXIMIZED, WINDOWPLACEMENT,
    };
    if hwnd == 0 {
        return None;
    }
    let handle = HWND(hwnd as *mut _);
    unsafe {
        if !IsWindowVisible(handle).as_bool() || IsIconic(handle).as_bool() {
            return None;
        }
        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        GetWindowPlacement(handle, &mut placement).ok()?;
        // The normal place is in work-area coordinates; the window sits on the screen's.
        let rect = placement.rcNormalPosition;
        let (dx, dy) = work_area_offset(handle);
        Some(SavedPlacement {
            x: rect.left + dx,
            y: rect.top + dy,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
            maximized: placement.showCmd == SW_SHOWMAXIMIZED.0 as u32,
        })
    }
}

/// How far the window's monitor's work area is from its top-left corner (a taskbar on the left
/// or at the top).
fn work_area_offset(hwnd: windows::Win32::Foundation::HWND) -> (i32, i32) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            (
                info.rcWork.left - info.rcMonitor.left,
                info.rcWork.top - info.rcMonitor.top,
            )
        } else {
            (0, 0)
        }
    }
}

fn save_placement(placement: &SavedPlacement) {
    let path = placement_path();
    if let (Some(folder), Ok(text)) = (path.parent(), serde_json::to_string(placement)) {
        let _ = std::fs::create_dir_all(folder);
        let _ = std::fs::write(&path, text);
    }
}
