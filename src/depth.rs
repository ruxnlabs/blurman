//! Depth of field: the window you use stays sharp, and the ones behind it blur, more the further
//! back they are.
//!
//! Each monitor gets a few panes of glass the size of its work area. Pane k sits directly beneath
//! the k-th window from the front, so it blurs everything further back; a window behind two panes
//! is blurred twice. The panes let clicks through, so a blurred window is clicked as usual, comes
//! to the front, and the panes restack under it. Then they fade in from clear, so the window you
//! left goes soft the way a camera pulls focus instead of all at once.
//!
//! A frosted window has its own glass right beneath it, from this Blurman or another one (a test
//! copy); a pane goes beneath that glass, so the two do not fight over the spot. Windows that are always on top, the taskbar, and anything
//! outside the work area stay above or outside the panes. A fullscreen window in front turns its
//! monitor's panes off.

use crate::glass::{GlassPane, GlassSession};
use crate::mapping::{BlurStyle, Finish, Look, Rgb, TintSource};
use crate::rules;
use crate::target::{self, LiveWindow};
use std::time::Duration;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDNEXT};

/// Windows deeper than this are as blurred as the last one.
const LAYERS: usize = 3;
/// How long the window you left takes to go soft.
const PULL: Duration = Duration::from_millis(240);
/// A window counts as on a monitor when this much of it is there in both directions.
const OVERLAP: i32 = 40;

struct Monitor {
    area: RECT,
    panes: Vec<GlassPane>,
    /// The window in front last time, to know when focus moved.
    front: Option<isize>,
}

#[derive(Default)]
pub struct Depth {
    settings: rules::Depth,
    monitors: Vec<Monitor>,
}

impl Depth {
    pub fn on(&self) -> bool {
        self.settings.on
    }

    /// Take new settings. Off closes every pane; a new blur or dim redraws them.
    pub fn configure(&mut self, glass: &mut GlassSession, settings: rules::Depth) {
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        if !settings.on {
            self.close();
            return;
        }
        let look = self.look();
        for monitor in &mut self.monitors {
            for pane in &mut monitor.panes {
                let _ = pane.set_look(glass, &look);
            }
        }
    }

    pub fn close(&mut self) {
        for monitor in self.monitors.drain(..) {
            for pane in monitor.panes {
                pane.close();
            }
        }
    }

    /// Restack every monitor's panes under its front windows. `active` false hides them (paused,
    /// or peeking).
    pub fn update(&mut self, glass: &mut GlassSession, active: bool) {
        if !self.settings.on {
            return;
        }
        if !active {
            for monitor in &mut self.monitors {
                monitor.front = None;
                for pane in &mut monitor.panes {
                    pane.hide();
                }
            }
            return;
        }
        self.follow_monitors(glass);
        let windows = target::stacked_windows();
        let own: Vec<HWND> = self
            .monitors
            .iter()
            .flat_map(|monitor| monitor.panes.iter().map(GlassPane::hwnd))
            .collect();
        for monitor in &mut self.monitors {
            let stack: Vec<&LiveWindow> = windows
                .iter()
                .filter(|window| overlaps(window.bounds, monitor.area))
                .collect();
            // A game or a video filling the monitor is left alone.
            if stack.first().is_some_and(|window| window.fullscreen) {
                monitor.front = None;
                for pane in &mut monitor.panes {
                    pane.hide();
                }
                continue;
            }
            let front = stack.first().map(|window| window.hwnd);
            let pulled = front.is_some() && front != monitor.front;
            monitor.front = front;
            for (index, pane) in monitor.panes.iter_mut().enumerate() {
                // A pane under window k blurs windows k+1 and on. With nothing behind, it would
                // only blur the wallpaper.
                let (Some(above), Some(_)) = (stack.get(index), stack.get(index + 1)) else {
                    pane.hide();
                    continue;
                };
                let insert = below_its_glass(target::hwnd_of(above.hwnd), &own);
                let shown = pane.shown().is_some();
                pane.place_flat(insert, monitor.area);
                if pulled || !shown {
                    pane.pull_focus(PULL);
                }
            }
        }
    }

    /// One set of panes per monitor, sized to its work area, made again when monitors change.
    fn follow_monitors(&mut self, glass: &mut GlassSession) {
        let areas = work_areas();
        let same = areas.len() == self.monitors.len()
            && areas
                .iter()
                .zip(&self.monitors)
                .all(|(area, monitor)| *area == monitor.area);
        if same {
            return;
        }
        self.close();
        let look = self.look();
        for area in areas {
            let mut panes = Vec::new();
            for _ in 0..LAYERS {
                match glass.open(area, &look) {
                    Ok(mut pane) => {
                        pane.in_front();
                        pane.hide();
                        panes.push(pane);
                    }
                    Err(err) => eprintln!("Depth of field: {err}"),
                }
            }
            self.monitors.push(Monitor {
                area,
                panes,
                front: None,
            });
        }
    }

    /// Plain frost, darkened a little: no milk, so it does not lighten in light mode.
    fn look(&self) -> Look {
        Look {
            transparency: 0,
            blur: self.settings.blur.clamp(crate::mapping::BLUR_MIN, crate::mapping::BLUR_MAX),
            style: BlurStyle::Frost,
            finish: Finish {
                tint: Rgb(0, 0, 0),
                tint_source: TintSource::Custom,
                tint_amount: self.settings.dim.min(rules::DEPTH_DIM_MAX),
                milk: 0,
                adapt_light: false,
                ..Finish::default()
            },
        }
    }
}

/// The window a pane goes beneath to sit under `window`: the window itself, or the frost glass
/// right under it. Not the pane's own kind, which is what it is lining up with.
fn below_its_glass(window: HWND, own: &[HWND]) -> HWND {
    let mut insert = window;
    for _ in 0..4 {
        let Ok(next) = (unsafe { GetWindow(insert, GW_HWNDNEXT) }) else {
            break;
        };
        if next.0.is_null() || own.contains(&next) || target::class_name(next) != "BlurmanGlass" {
            break;
        }
        insert = next;
    }
    insert
}

fn overlaps(a: RECT, b: RECT) -> bool {
    let width = a.right.min(b.right) - a.left.max(b.left);
    let height = a.bottom.min(b.bottom) - a.top.max(b.top);
    // A sliver from a window on the next monitor does not count.
    width > OVERLAP && height > OVERLAP
}

/// Every monitor's work area: over the whole monitor the panes would also blur the taskbar, and
/// any bar or dock that is not always on top.
fn work_areas() -> Vec<RECT> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _dc: HDC,
        _rect: *mut RECT,
        param: LPARAM,
    ) -> BOOL {
        let areas = &mut *(param.0 as *mut Vec<RECT>);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            areas.push(info.rcWork);
        }
        BOOL(1)
    }
    let mut areas: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut areas as *mut Vec<RECT> as isize),
        );
    }
    // Debug builds can keep it to one monitor, for trying it beside a Blurman in use:
    // BLURMAN_DEPTH_AT=x,y, a point on that monitor.
    #[cfg(debug_assertions)]
    if let Some((x, y)) = std::env::var("BLURMAN_DEPTH_AT").ok().and_then(|at| {
        let (x, y) = at.split_once(',')?;
        Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
    }) {
        areas.retain(|area| area.left <= x && x < area.right && area.top <= y && y < area.bottom);
    }
    areas
}
