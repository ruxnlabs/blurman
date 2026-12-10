//! A slider in Guesthouse's look: a whole number dragged along a track, with the value written after
//! it. The track takes a press anywhere on it and follows the pointer until the button is let go,
//! even outside the slider (GPUI hands a drag only to what is under the pointer, so the slider
//! listens to the window's mouse while it is held).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, CursorStyle, DispatchPhase, HitboxBehavior, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, SharedString, Styled, Window,
    canvas, div, px, relative,
};

use crate::drive;
use crate::theme::Palette;

thread_local! {
    /// The slider being dragged, by id.
    static DRAGGING: RefCell<Option<SharedString>> = const { RefCell::new(None) };
}

type Change = Rc<dyn Fn(i32, &mut Window, &mut App)>;

/// A slider from `min` to `max` at `value`, `width` pixels long, with `value` and `unit` after it.
/// `on_change` gets each new whole value as it is dragged. A script sets it with `set NAME = N`.
#[allow(clippy::too_many_arguments, reason = "a slider's range, look and what it changes")]
pub fn slider(
    id: &str,
    name: &str,
    value: i32,
    min: i32,
    max: i32,
    unit: &str,
    width: f32,
    enabled: bool,
    p: &Palette,
    on_change: impl Fn(i32, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_change: Change = Rc::new(on_change);
    let set = on_change.clone();
    drive::field(name, &value.to_string(), move |text, w, cx| {
        if let Ok(v) = text.trim().parse::<i32>() {
            set(v.clamp(min, max), w, cx);
        }
    });
    let span = (max - min).max(1) as f32;
    let fraction = ((value - min) as f32 / span).clamp(0.0, 1.0);
    let id: SharedString = id.to_owned().into();
    let (fill, rest, knob_ring, knob) = if enabled {
        (p.accent, p.surface1, p.border_strong, p.accent)
    } else {
        (p.muted, p.surface0, p.border, p.muted)
    };
    const KNOB: f32 = 18.0;

    // The track, its filled part, and the knob, over a canvas that takes the pointer.
    let track = div()
        .relative()
        .w(px(width))
        .h(px(KNOB + 4.0))
        .flex_shrink_0()
        .child(
            div()
                .absolute()
                .left(px(KNOB / 2.0))
                .right(px(KNOB / 2.0))
                .top(px((KNOB + 4.0) / 2.0 - 2.0))
                .h(px(4.0))
                .rounded_full()
                .bg(rest)
                .child(div().h_full().w(relative(fraction)).rounded_full().bg(fill)),
        )
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px((width - KNOB) * fraction))
                .size(px(KNOB))
                .rounded_full()
                .bg(p.card_bg)
                .border_1()
                .border_color(knob_ring)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(10.0)).rounded_full().bg(knob)),
        )
        .child({
            let id = id.clone();
            canvas(
                move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |bounds, hitbox, window, _| {
                    if !enabled {
                        return;
                    }
                    window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                    let at = move |x: Pixels| -> i32 {
                        let start = bounds.origin.x + px(KNOB / 2.0);
                        let length = (bounds.size.width - px(KNOB)).max(px(1.0));
                        let t = ((x - start) / length).clamp(0.0, 1.0);
                        min + (t * span).round() as i32
                    };
                    let last = Rc::new(RefCell::new(value));
                    {
                        let (id, change, last) = (id.clone(), on_change.clone(), last.clone());
                        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && hitbox.is_hovered(window) {
                                DRAGGING.with(|d| *d.borrow_mut() = Some(id.clone()));
                                let v = at(e.position.x);
                                *last.borrow_mut() = v;
                                change(v, window, cx);
                                cx.stop_propagation();
                            }
                        });
                    }
                    {
                        let (id, change, last) = (id.clone(), on_change.clone(), last.clone());
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || e.pressed_button != Some(MouseButton::Left) {
                                return;
                            }
                            if DRAGGING.with(|d| d.borrow().as_ref() == Some(&id)) {
                                let v = at(e.position.x);
                                if *last.borrow() != v {
                                    *last.borrow_mut() = v;
                                    change(v, window, cx);
                                }
                            }
                        });
                    }
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                            DRAGGING.with(|d| {
                                if d.borrow().as_ref() == Some(&id) {
                                    *d.borrow_mut() = None;
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });

    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(track)
        .child(
            div()
                .w(px(44.0))
                .flex()
                .justify_end()
                .text_size(px(12.5))
                .text_color(p.subtext)
                .child(format!("{value}{unit}")),
        )
        .into_any_element()
}

/// Whether a slider is being dragged now (the app may wait to save until it is let go).
pub fn dragging() -> bool {
    DRAGGING.with(|d| d.borrow().is_some())
}
