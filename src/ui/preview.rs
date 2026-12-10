//! The Apps page's preview: sample shapes behind a pane of the app's glass, with the app faded over
//! the pane as much as its transparency says.
//!
//! GPUI cannot blur what is drawn under an element, so the pane draws the shapes behind it again,
//! softened by a shadow as wide as the glass's blur, with the finish's saturation, contrast, milk
//! and tint worked into their colors. It follows the sliders as they move; grain shows only on
//! the real glass. Acrylic is Windows' own glass: it is shown as frost at acrylic's strength,
//! milky by its slider, as the WinUI preview did.

use crate::mapping::{self, BlurStyle, Look, Rgb};
use blurman_ui::Palette;
use gpui::prelude::FluentBuilder;
use gpui::{
    div, point, px, AnyElement, BoxShadow, Div, Hsla, IntoElement, ParentElement, Rgba, Styled,
};

const HEIGHT: f32 = 150.0;
/// The pane of glass: this far in from the preview's sides, and down from its top.
const PANE_SIDE: f32 = 96.0;
const PANE_TOP: f32 = 22.0;

/// A round shape behind the glass: its size, where it is (from the left or the right edge, and
/// from the top), and its color.
struct Blob {
    size: f32,
    left: Option<f32>,
    right: Option<f32>,
    top: f32,
    color: Rgb,
}

/// A bar of "text" behind the glass.
struct Bar {
    width: f32,
    left: f32,
    top: f32,
}

const BLOBS: [Blob; 3] = [
    Blob { size: 120.0, left: Some(28.0), right: None, top: 8.0, color: Rgb(0xF5, 0x9E, 0x0B) },
    Blob { size: 96.0, left: Some(250.0), right: None, top: 48.0, color: Rgb(0x14, 0xB8, 0xA6) },
    Blob { size: 136.0, left: None, right: Some(20.0), top: 6.0, color: Rgb(0x8B, 0x5C, 0xF6) },
];
const BARS: [Bar; 2] = [
    Bar { width: 200.0, left: 126.0, top: 34.0 },
    Bar { width: 140.0, left: 156.0, top: 100.0 },
];
const INK: Rgb = Rgb(0x1F, 0x29, 0x37);

pub fn preview(look: &Look, dark: bool, p: &Palette) -> AnyElement {
    let (desk, app_fill, line) = if dark {
        (Rgb(0x22, 0x31, 0x4D), Rgb(0x20, 0x20, 0x20), Rgb(0x4A, 0x4F, 0x57))
    } else {
        (Rgb(0xB9, 0xC9, 0xE4), Rgb(0xFF, 0xFF, 0xFF), Rgb(0xC9, 0xCE, 0xD6))
    };
    // As the glass behind the app is drawn: milky while Windows apps are in light mode.
    let mut finish = look.finish.shown(!crate::system::system_colors().dark);
    let radius = match look.style {
        BlurStyle::Frost => mapping::blur_strength_to_radius(look.blur),
        // Acrylic's slider sets how milky it is.
        BlurStyle::Acrylic => {
            finish.milk = finish.milk.max((look.blur as f32 * 0.7) as u8);
            mapping::blur_strength_to_radius(mapping::BLUR_MAX) * 0.6
        }
    };
    let tint = crate::glass::tint_now(&finish);
    let tint_amount = match look.style {
        BlurStyle::Acrylic => 0.55,
        BlurStyle::Frost => finish.tint_amount as f32 / 100.0,
    };
    let shade = |color: Rgb| -> Rgb {
        let channels = [color.0 as f32, color.1 as f32, color.2 as f32];
        let grey = (channels[0] + channels[1] + channels[2]) / 3.0;
        let saturation = finish.saturation as f32 / 100.0;
        let contrast = 1.0 + finish.contrast as f32 / 100.0 * 0.6;
        let milk = finish.milk as f32 / 100.0 * 0.6;
        let channel = |c: f32| -> u8 {
            let saturated = grey + (c - grey) * saturation;
            let contrasted = 128.0 + (saturated - 128.0) * contrast;
            let milky = contrasted + (242.0 - contrasted) * milk;
            milky.round().clamp(0.0, 255.0) as u8
        };
        Rgb(channel(channels[0]), channel(channels[1]), channel(channels[2]))
    };

    // The desk: the shapes as they are.
    let mut desk_layer = div().absolute().top_0().left_0().size_full();
    for blob in &BLOBS {
        desk_layer = desk_layer.child(place(blob, 0.0, 0.0).rounded_full().bg(rgba(blob.color, 1.0)));
    }
    for bar in &BARS {
        desk_layer = desk_layer.child(
            div()
                .absolute()
                .left(px(bar.left))
                .top(px(bar.top))
                .w(px(bar.width))
                .h(px(9.0))
                .rounded(px(4.5))
                .bg(rgba(INK, 0.55)),
        );
    }

    // The pane: the same shapes, softened and in the finish's colors, under the tint.
    let soft = |color: Rgb, alpha: f32| BoxShadow {
        color: Hsla::from(rgba(color, alpha)),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(radius),
        spread_radius: px(-radius * 0.35),
    };
    let mut glass = div()
        .absolute()
        .left(px(PANE_SIDE))
        .right(px(PANE_SIDE))
        .top(px(PANE_TOP))
        .bottom_0()
        .rounded_t(px(8.0))
        .overflow_hidden()
        .bg(rgba(shade(desk), 1.0));
    for blob in &BLOBS {
        glass = glass.child(
            place(blob, PANE_SIDE, PANE_TOP)
                .rounded_full()
                .shadow(vec![soft(shade(blob.color), 1.0)]),
        );
    }
    for bar in &BARS {
        glass = glass.child(
            div()
                .absolute()
                .left(px(bar.left - PANE_SIDE))
                .top(px(bar.top - PANE_TOP))
                .w(px(bar.width))
                .h(px(9.0))
                .rounded(px(4.5))
                .shadow(vec![soft(shade(INK), 0.45)]),
        );
    }
    glass = glass
        .when(tint_amount > 0.0, |d| {
            d.child(div().absolute().top_0().left_0().size_full().bg(rgba(tint, tint_amount)))
        })
        // The app, faded over its glass.
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(rgba(app_fill, 1.0 - look.transparency as f32 / 100.0))
                .px(px(16.0))
                .pt(px(14.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(bar_shape(64.0, line))
                        .child(bar_shape(30.0, line)),
                )
                .child(bar_shape(240.0, line))
                .child(bar_shape(180.0, line))
                .child(bar_shape(210.0, line)),
        );

    div()
        .relative()
        .w_full()
        .h(px(HEIGHT))
        .flex_shrink_0()
        .rounded(px(10.0))
        .overflow_hidden()
        .border_1()
        .border_color(p.border)
        .bg(rgba(desk, 1.0))
        .child(desk_layer)
        .child(glass)
        .child(
            div()
                .absolute()
                .left(px(10.0))
                .bottom(px(8.0))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(5.0))
                .bg(p.card_bg)
                .text_size(px(11.5))
                .text_color(p.text)
                .child("Preview"),
        )
        .into_any_element()
}

/// A blob where it sits, seen from a layer `dx`, `dy` in from the preview's left and top (a
/// right-anchored blob keeps its distance from the right edge, which the pane is in from too).
fn place(blob: &Blob, dx: f32, dy: f32) -> Div {
    let d = div()
        .absolute()
        .top(px(blob.top - dy))
        .size(px(blob.size));
    match (blob.left, blob.right) {
        (Some(left), _) => d.left(px(left - dx)),
        (None, Some(right)) => d.right(px(right - dx)),
        (None, None) => d,
    }
}

fn bar_shape(width: f32, color: Rgb) -> Div {
    div()
        .w(px(width))
        .max_w_full()
        .h(px(9.0))
        .rounded(px(4.5))
        .bg(rgba(color, 1.0))
}

fn rgba(color: Rgb, alpha: f32) -> Rgba {
    Rgba {
        r: color.0 as f32 / 255.0,
        g: color.1 as f32 / 255.0,
        b: color.2 as f32 / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}
