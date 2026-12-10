//! State shared by the window, the tray, and the effect thread.

use crate::mapping::Look;
use crate::rules::HotkeyAction;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, SW_RESTORE, SW_SHOW,
};

/// A slider change to apply on the panes already tracking `process`. Not a full reload.
#[derive(Clone)]
pub struct Tweak {
    pub process: String,
    pub look: Look,
}

/// A value one thread writes and another reads. The window reads it again every second.
pub struct Slot<T>(Mutex<T>);

impl<T: Clone + Default> Slot<T> {
    fn new() -> Self {
        Self(Mutex::new(T::default()))
    }

    pub fn get(&self) -> T {
        self.0.lock().map(|value| value.clone()).unwrap_or_default()
    }

    fn put(&self, value: T) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = value;
        }
    }

    pub fn take(&self) -> T {
        self.0
            .lock()
            .map(|mut value| std::mem::take(&mut *value))
            .unwrap_or_default()
    }
}

pub struct Shared {
    pub fallback: AtomicBool,
    /// The effect thread's hidden host window.
    pub host: AtomicIsize,
    /// The Blurman window while it is open, so a second launch or the tray can bring it forward.
    pub main_window: AtomicIsize,
    /// The UI thread's hidden window (the tray icon's), sent `ui::WM_OPEN` and the like.
    pub ui_window: AtomicIsize,
    /// Set by Exit in the tray menu: the next close quits instead of going to the tray.
    pub exiting: AtomicBool,
    /// Bumped whenever the rules file is reloaded, so the window can pick up outside edits.
    pub rules_generation: AtomicU64,
    /// Bumped whenever the effect thread reads settings.json again, so the window can pick up
    /// presets and shortcuts changed from outside, as `blurman import` does.
    pub settings_generation: AtomicU64,
    pub worker_done: AtomicBool,
    status: Mutex<String>,
    /// Slider edits waiting for the effect thread. One slot per process; a newer drag replaces it.
    tweaks: Mutex<Vec<Tweak>>,
    /// Why every app is put back without a manual pause, like battery saver.
    pub auto_paused: Slot<Option<String>>,
    /// Shortcuts that could not be registered, and why. Empty when they all work.
    pub hotkey_problems: Slot<Vec<(HotkeyAction, String)>>,
    /// The app clicked with the window picker, waiting for the window to select it.
    pub picked: Slot<Option<String>>,
    /// The last app window you used that was not Blurman or the shell, for the tray.
    pub last_app: AtomicIsize,
    /// A short confirmation from another thread, shown by the window like its own.
    pub notice: Slot<Option<String>>,
    /// The window is waiting for the keys of a new shortcut. The shortcuts are let go for that
    /// long, so pressing the current keys records them instead of running them.
    pub recording_shortcut: AtomicBool,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            fallback: AtomicBool::new(false),
            host: AtomicIsize::new(0),
            main_window: AtomicIsize::new(0),
            ui_window: AtomicIsize::new(0),
            exiting: AtomicBool::new(false),
            rules_generation: AtomicU64::new(0),
            settings_generation: AtomicU64::new(0),
            worker_done: AtomicBool::new(false),
            status: Mutex::new(String::new()),
            tweaks: Mutex::new(Vec::new()),
            auto_paused: Slot::new(),
            hotkey_problems: Slot::new(),
            picked: Slot::new(),
            last_app: AtomicIsize::new(0),
            notice: Slot::new(),
            recording_shortcut: AtomicBool::new(false),
        })
    }

    pub fn set_notice(&self, text: impl Into<String>) {
        self.notice.put(Some(text.into()));
    }

    pub fn set_auto_paused(&self, reason: Option<String>) {
        self.auto_paused.put(reason);
    }

    pub fn set_hotkey_problems(&self, problems: Vec<(HotkeyAction, String)>) {
        self.hotkey_problems.put(problems);
    }

    pub fn set_picked(&self, process: Option<String>) {
        self.picked.put(process);
    }

    /// Ask the UI thread to bring the tray menu up to date with the rules file.
    pub fn sync_tray(&self) {
        self.tell_ui(crate::ui::WM_SYNC);
    }

    /// Ask the UI thread to close Blurman, as the tray's Exit does.
    pub fn exit_app(&self) {
        self.tell_ui(crate::ui::WM_EXIT);
    }

    /// Post `message` to the UI thread's hidden window, if it has one yet.
    fn tell_ui(&self, message: u32) {
        let hwnd = crate::target::hwnd_of(self.ui_window.load(Ordering::SeqCst));
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(hwnd),
                message,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub fn push_tweak(&self, tweak: Tweak) {
        let Ok(mut tweaks) = self.tweaks.lock() else {
            return;
        };
        if let Some(existing) = tweaks
            .iter_mut()
            .find(|item| item.process.eq_ignore_ascii_case(&tweak.process))
        {
            *existing = tweak;
        } else {
            tweaks.push(tweak);
        }
    }

    pub fn take_tweaks(&self) -> Vec<Tweak> {
        self.tweaks
            .lock()
            .map(|mut tweaks| std::mem::take(&mut *tweaks))
            .unwrap_or_default()
    }

    pub fn set_status(&self, text: impl Into<String>) {
        if let Ok(mut slot) = self.status.lock() {
            *slot = text.into();
        }
    }

    pub fn status(&self) -> String {
        self.status
            .lock()
            .map(|text| text.clone())
            .unwrap_or_default()
    }

    /// Bring the Blurman window forward, or open it from the tray. Works from any thread. A window
    /// in the tray is hidden, not closed: the UI thread shows it, so it knows it is on screen.
    pub fn show_window(&self) {
        let hwnd = crate::target::hwnd_of(self.main_window.load(Ordering::SeqCst));
        if hwnd.0.is_null() || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            self.tell_ui(crate::ui::WM_OPEN);
            return;
        }
        unsafe {
            let command = if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindowAsync(hwnd, command);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    /// Ask the effect thread to put every app back, and wait for it to finish.
    pub fn shutdown_worker(&self, timeout: Duration) {
        let hwnd = crate::target::hwnd_of(self.host.load(Ordering::SeqCst));
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(hwnd),
                crate::ipc::msg_shutdown(),
                WPARAM(0),
                LPARAM(0),
            );
        }
        let start = Instant::now();
        while !self.worker_done.load(Ordering::SeqCst) && start.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
