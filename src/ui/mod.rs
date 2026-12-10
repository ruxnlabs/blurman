//! Blurman's window and tray icon: GPUI in Guesthouse's look (the parts are in crates/blurman-ui,
//! after Espalier's espalier-ui), drawn by GPUI's own DirectX renderer. One window with a titlebar
//! of its own, a sidebar with what Blurman is doing at its top, and Settings-style rows in cards.
//!
//! The window drives the effect thread as the command line does: rules and settings are saved and
//! the effect thread is signalled, and a slider moving goes out as a live tweak.
//!
//! GPUI ends an app whose last window closes, so while Blurman keeps to the tray its window is
//! never closed: it hides, and comes back from the icon.

mod apps;
mod home;
mod pages;
mod preview;
mod tray;
mod widgets;
mod window;

use crate::shared::Shared;
use blurman_ui::{AccentColor, BackdropMode, CustomThemeColors, Palette, ThemeFlavor};
use std::cell::Cell;
use std::sync::{Arc, OnceLock};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, MSG, PM_REMOVE, WH_GETMESSAGE, WM_APP, WM_KEYDOWN,
    WM_SYSKEYDOWN,
};

/// Asks the UI thread to show the window: from a second launch, the tray or a shortcut.
pub const WM_OPEN: u32 = WM_APP + 2;
/// Asks the UI thread to look at the rules again, after the effect thread reloaded them.
pub const WM_SYNC: u32 = WM_APP + 3;
/// Asks the UI thread to close Blurman, as the tray's Exit does: Windows is ending it, for an
/// update or a sign-out, and the effect thread has put the apps back.
pub const WM_EXIT: u32 = WM_APP + 4;

/// The icon, from assets/icon (rendered by assets/icon/render.ps1).
const TRAY_ICO: &[u8] = include_bytes!("../../assets/tray.ico");
const TRAY_PAUSED_ICO: &[u8] = include_bytes!("../../assets/tray-paused.ico");

/// What reaches the window from outside it: the tray icon and the other threads.
pub enum Event {
    /// Show the window: the icon was clicked, or another thread or launch asked.
    Open,
    /// An item of the icon's menu, by its key.
    Menu(String),
    /// The rules or settings changed on disk: look at them again.
    Changed,
    /// Close Blurman, because Windows is ending it.
    Exit,
}

/// The tray's icon files, which Windows wants by path: written once beside the other temporary
/// files of this profile.
struct IconFiles {
    tray: String,
    paused: String,
}

fn icon_files() -> &'static IconFiles {
    static FILES: OnceLock<IconFiles> = OnceLock::new();
    FILES.get_or_init(|| {
        let write = |name: &str, bytes: &[u8]| {
            let path =
                std::env::temp_dir().join(format!("{}-{name}", crate::ipc::scoped("blurman")));
            if std::fs::read(&path).ok().as_deref() != Some(bytes) {
                let _ = std::fs::write(&path, bytes);
            }
            path.to_string_lossy().into_owned()
        };
        IconFiles {
            tray: write("tray.ico", TRAY_ICO),
            paused: write("tray-paused.ico", TRAY_PAUSED_ICO),
        }
    })
}

thread_local! {
    /// The virtual-key code of the key press being handled now, for the shortcut recorder: GPUI
    /// gives the key's name, and the number pad's digits and the keys Shift changes need the code.
    static LAST_KEY: Cell<u32> = const { Cell::new(0) };
}

/// Sees each key press as the UI thread takes it off its queue, before GPUI handles it.
unsafe extern "system" fn watch_keys(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 == PM_REMOVE.0 as usize {
        let message = &*(lparam.0 as *const MSG);
        if message.message == WM_KEYDOWN || message.message == WM_SYSKEYDOWN {
            LAST_KEY.with(|key| key.set(message.wParam.0 as u32));
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// The key press being handled now.
pub(crate) fn last_key() -> u32 {
    LAST_KEY.with(|key| key.get())
}

/// Run the window and the tray icon until Exit, or until the window closes while Blurman does
/// not keep to the tray. With `startup`, start in the tray.
pub fn run(shared: Arc<Shared>, startup: bool) -> Result<(), String> {
    unsafe {
        let _ = SetWindowsHookExW(
            WH_GETMESSAGE,
            Some(watch_keys),
            None,
            GetCurrentThreadId(),
        );
    }
    window::run(shared, startup)
}

/// The palette for these settings, as Windows has light and dark now.
pub fn palette(appearance: &crate::rules::Appearance, os: gpui::WindowAppearance) -> Palette {
    Palette::build(
        flavor(appearance),
        accent(appearance),
        backdrop(appearance),
        &CustomThemeColors::default(),
        os,
    )
}

/// Light, dark, or as Windows has it ("windows", the setting's old default, is System).
pub fn flavor(appearance: &crate::rules::Appearance) -> ThemeFlavor {
    match appearance.theme.as_str() {
        "light" => ThemeFlavor::Light,
        "dark" => ThemeFlavor::Dark,
        _ => ThemeFlavor::System,
    }
}

/// The accent: Guesthouse's three ("Windows", the setting's old default, is Blue).
pub fn accent(appearance: &crate::rules::Appearance) -> AccentColor {
    match appearance.accent.to_lowercase().as_str() {
        "mauve" => AccentColor::Mauve,
        "lavender" => AccentColor::Lavender,
        _ => AccentColor::Blue,
    }
}

/// The window's backdrop, as the settings say it.
pub fn backdrop(appearance: &crate::rules::Appearance) -> BackdropMode {
    match appearance.backdrop() {
        "subtle" => BackdropMode::Subtle,
        "solid" => BackdropMode::Solid,
        _ => BackdropMode::FrostedGlass,
    }
}

/// The window's font: SF Pro Display where it's installed, else the system's (Segoe UI); and
/// for scripts it lacks, Sylfaen before Windows' own fallback. (As Espalier's: font tools that put
/// SF Pro in Segoe UI's place leave the real Segoe UI under the same name, which GPUI mixes up.)
pub fn with_fallback_fonts<E: gpui::Styled>(mut e: E, cx: &gpui::App) -> E {
    thread_local! {
        static SF_PRO: std::cell::OnceCell<bool> = const { std::cell::OnceCell::new() };
    }
    let sf_pro = SF_PRO.with(|s| {
        *s.get_or_init(|| {
            cx.text_system()
                .all_font_names()
                .iter()
                .any(|f| f == "SF Pro Display")
        })
    });
    let style = e.text_style().get_or_insert_with(Default::default);
    if sf_pro {
        style.font_family = Some("SF Pro Display".into());
    }
    style.font_fallbacks = Some(gpui::FontFallbacks::from_fonts(vec!["Sylfaen".into()]));
    e
}
