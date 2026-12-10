//! The icon in the notification area, and the UI thread's hidden window.
//!
//! Windows' own Shell_NotifyIcon with a hidden window of ours for its callbacks, on the UI thread
//! (after Espalier's, which has it from Remoteman Host). The hidden window is there whether or not
//! the icon is shown: the effect thread and a second launch reach the UI thread through it
//! (`Shared::show_window`, `sync_tray`, `exit_app` post `WM_OPEN`, `WM_SYNC` and `WM_EXIT`). A
//! click on the icon, a pick from its menu and those messages go to the app through `events`; the
//! menu is Windows' own popup menu, from the items the app last gave (`set_menu`), so it shows at
//! once.

use std::cell::RefCell;
use std::sync::mpsc::Sender;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4, NOTIFY_ICON_DATA_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, GetCursorPos, GetSystemMetrics, LoadImageW, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenuEx, HICON, HMENU, IMAGE_ICON,
    LR_LOADFROMFILE, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSGFLT_ALLOW,
    SM_CXSMICON, SM_CYSMICON, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CONTEXTMENU, WM_NULL, WM_USER, WNDCLASSW,
};

use super::Event;

const CLASS: PCWSTR = w!("blurman-notifyicon");
const CALLBACK: u32 = WM_USER + 1;
const ID: u32 = 1;
/// The icon chosen with the keyboard (NIN_SELECT | NINF_KEY).
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// An item of the icon's menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A line that can be chosen, the key the app gets for it, and whether it has a tick.
    Action {
        key: String,
        text: String,
        checked: bool,
    },
    /// A line that opens more lines.
    Submenu(String, Vec<Item>),
    Separator,
}

impl Item {
    pub fn action(key: impl Into<String>, text: &str) -> Item {
        Item::Action {
            key: key.into(),
            text: menu_text(text),
            checked: false,
        }
    }

    pub fn checked(key: impl Into<String>, text: &str, checked: bool) -> Item {
        Item::Action {
            key: key.into(),
            text: menu_text(text),
            checked,
        }
    }
}

/// A menu item's words, without control characters, and an ampersand shown as itself (Windows'
/// menus take a single one as the next letter's underline).
pub fn menu_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('&', "&&")
}

struct Tray {
    hwnd: HWND,
    events: Sender<Event>,
    menu: Vec<Item>,
    tip: String,
    icon: HICON,
    /// Whether the icon is in the notification area now.
    shown: bool,
    taskbar_created: u32,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Makes the hidden window (no icon yet) and returns it, for `Shared::ui_window`.
pub fn start(events: Sender<Event>) -> Option<isize> {
    // SAFETY: a window class and a hidden window of this module, on this (the UI) thread.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("blurman-notifyicon"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(err) => {
                eprintln!("No notification icon ({err}).");
                return None;
            }
        }
    };
    // SAFETY: plain calls on our window.
    let taskbar_created = unsafe {
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        // So Explorer may reach it from another integrity level.
        let _ = ChangeWindowMessageFilterEx(hwnd, CALLBACK, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, taskbar_created, MSGFLT_ALLOW, None);
        taskbar_created
    };
    TRAY.with(|t| {
        *t.borrow_mut() = Some(Tray {
            hwnd,
            events,
            menu: Vec::new(),
            tip: String::new(),
            icon: HICON::default(),
            shown: false,
            taskbar_created,
        });
    });
    Some(hwnd.0 as isize)
}

/// The icon in the notification area with this picture (an .ico file) and tooltip, or none.
pub fn show(icon_file: Option<&str>, tip: &str) {
    let Some(file) = icon_file else {
        remove();
        return;
    };
    // SAFETY: plain calls on the icon file.
    let icon = unsafe {
        LoadImageW(
            None,
            &HSTRING::from(file),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_LOADFROMFILE,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default()
    };
    let add = TRAY.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut() else { return false };
        t.icon = icon;
        t.tip = tip.to_owned();
        if t.shown {
            let data = t.data(NIF_ICON | NIF_TIP | NIF_SHOWTIP);
            // SAFETY: plain call.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
        !t.shown
    });
    if add {
        self::add();
    }
}

/// The icon in the notification area, as the app last said.
fn add() {
    TRAY.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut() else { return };
        let mut data = t.data(NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP);
        // SAFETY: plain calls with data that lives through them.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                eprintln!("The notification icon could not be added.");
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
        t.shown = true;
    });
}

/// The menu to show the next time the icon is right-clicked.
pub fn set_menu(items: Vec<Item>) {
    TRAY.with(|t| {
        if let Some(t) = t.borrow_mut().as_mut() {
            t.menu = items;
        }
    });
}

/// Takes the icon away (as the app ends, or Blurman stops keeping to the tray).
pub fn remove() {
    TRAY.with(|t| {
        if let Some(t) = t.borrow_mut().as_mut() {
            if t.shown {
                let data = t.data(Default::default());
                // SAFETY: plain call.
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                }
                t.shown = false;
            }
        }
    });
}

impl Tray {
    fn data(&self, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ID,
            uFlags: flags,
            uCallbackMessage: CALLBACK,
            hIcon: self.icon,
            ..Default::default()
        };
        fill(&mut data.szTip, &self.tip);
        data
    }
}

/// `text` into a null-terminated buffer, cut to fit, without null characters or half a pair.
fn fill<const N: usize>(buffer: &mut [u16; N], text: &str) {
    let units: Vec<u16> = text.encode_utf16().filter(|u| *u != 0).collect();
    let mut length = units.len().min(N - 1);
    if length < units.len() && length > 0 && (0xD800..0xDC00).contains(&units[length - 1]) {
        length -= 1;
    }
    buffer[..length].copy_from_slice(&units[..length]);
    buffer[length] = 0;
}

fn send(event: Event) {
    TRAY.with(|t| {
        // (Not while the app's own call into Windows is under way and holds it.)
        if let Ok(t) = t.try_borrow() {
            if let Some(t) = t.as_ref() {
                let _ = t.events.send(event);
            }
        }
    });
}

/// Adds `items` to `menu`; the keys of the lines that can be chosen go into `keys`, whose index
/// (from 1) is the line's command.
///
/// SAFETY: `menu` is a menu of ours.
unsafe fn append(menu: HMENU, items: &[Item], keys: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Action { key, text, checked } => {
                keys.push(key.clone());
                let flags = if *checked {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let _ = AppendMenuW(menu, flags, keys.len(), &HSTRING::from(text.as_str()));
            }
            Item::Submenu(text, sub) => {
                let Ok(submenu) = CreatePopupMenu() else {
                    continue;
                };
                append(submenu, sub, keys);
                // The submenu is destroyed with its parent.
                let _ = AppendMenuW(
                    menu,
                    MF_STRING | MF_POPUP,
                    submenu.0 as usize,
                    &HSTRING::from(text.as_str()),
                );
            }
            Item::Separator => {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
        }
    }
}

/// The menu at the pointer (or where the icon said), and what was picked from it.
fn show_menu(hwnd: HWND, at: Option<POINT>) {
    let items = TRAY.with(|t| {
        t.borrow()
            .as_ref()
            .map(|t| t.menu.clone())
            .unwrap_or_default()
    });
    if items.is_empty() {
        return;
    }
    let mut keys = Vec::new();
    // SAFETY: a menu of ours, shown and destroyed here; TrackPopupMenuEx runs its own loop, which
    // dispatches the app's messages meanwhile (nothing of the app is borrowed here).
    let picked = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        append(menu, &items, &mut keys);
        let at = at.unwrap_or_else(|| {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            p
        });
        // So the menu goes when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        picked.0 as usize
    };
    if picked > 0 {
        if let Some(key) = keys.get(picked - 1) {
            send(Event::Menu(key.clone()));
        }
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_created = TRAY
        .with(|t| {
            t.try_borrow()
                .ok()
                .and_then(|t| t.as_ref().map(|t| t.taskbar_created))
        })
        .unwrap_or(u32::MAX);
    if message == taskbar_created {
        // Explorer restarted: the icon again, if it was shown.
        let shown = TRAY.with(|t| t.borrow().as_ref().is_some_and(|t| t.shown));
        if shown {
            add();
        }
        return LRESULT(0);
    }
    match message {
        super::WM_OPEN => {
            send(Event::Open);
            return LRESULT(0);
        }
        super::WM_SYNC => {
            send(Event::Changed);
            return LRESULT(0);
        }
        super::WM_EXIT => {
            send(Event::Exit);
            return LRESULT(0);
        }
        _ => {}
    }
    if message == CALLBACK {
        // Version 4: the event in lParam's low word, the anchor in wParam.
        let event = (lparam.0 as u32) & 0xFFFF;
        let at = POINT {
            x: wparam.0 as u16 as i16 as i32,
            y: (wparam.0 >> 16) as u16 as i16 as i32,
        };
        let at = (at.x != 0 || at.y != 0).then_some(at);
        match event {
            e if e == NIN_SELECT || e == NIN_KEYSELECT => send(Event::Open),
            WM_CONTEXTMENU => show_menu(hwnd, at),
            _ => {}
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_words() {
        assert_eq!(menu_text("Tom & Jerry\t"), "Tom && Jerry");
    }
}
