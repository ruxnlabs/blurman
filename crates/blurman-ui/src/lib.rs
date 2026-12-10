//! Blurman's GPUI interface, in Guesthouse's look (the parts are Espalier's `espalier-ui`, which
//! has them from Remoteman's `remoteman-ui` and Guesthouse's `shared/ui`).
//!
//! - `theme`: the palette (System, Dark, Light, Custom; accent; Frosted Glass, Subtle, Solid);
//! - `components`: cards, setting rows, buttons, switches, badges, banners;
//! - `app_window`: the main window's parts: titlebar, sidebar, cards of rows, switches, choices,
//!   drop-downs and menus, a dialog, a toast;
//! - `slider`: a value dragged along a track;
//! - `text_input`: a one-line text field;
//! - `window_buttons`: the window's minimize, maximize and close buttons, drawn;
//! - `window_placement`: a new window centred on the monitor under the pointer;
//! - `drive`: a test script's way to read and press what a window shows (none of it has UI
//!   Automation roles yet).
//!
//! Blurman is a Windows program, so this is Windows only.

pub mod app_window;
pub mod components;
pub mod drive;
pub mod slider;
pub mod text_input;
pub mod theme;
pub mod window_buttons;
pub mod window_placement;

pub use theme::{AccentColor, BackdropMode, CustomThemeColors, Palette, ThemeFlavor, resolve_flavor};
