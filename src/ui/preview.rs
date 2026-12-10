//! The Apps page's preview: a bit of desktop (shapes and lines of text) with an app window over
//! it, the window's own glass behind it, and the window faded as much as its transparency says.
//!
//! GPUI cannot blur what is drawn under an element, so the window's pane draws the desktop behind
//! it again, softened by shadows as wide as the glass's blur, with the finish's saturation,
//! contrast, milk and tint worked into their colors. It follows the sliders as they move; grain
//! shows only on the real glass. Acrylic is Windows' own glass: it is shown as frost at acrylic's
//! strength, milky by its slider.

use crate::mapping::{self, BlurStyle, Look, Rgb};
use blurman_ui::Palette;
use gpui::prelude::FluentBuilder;
use gpui::{div, point, px, AnyElement, BoxShadow, Div, Hsla, IntoElement, ParentElement, Rgba, Styled};

/// A round shape on the desktop: its size (of the preview's height), the left of it (of the
/// width), its top (of the height), and its color.
struct Blob {
    size: f32,
    left: f32,
    top: f32,
    color: Rgb,
}

/// A line of "text" on the desktop: its width and left (of the width), and its top (of the height).
struct Bar {
    width: f32,
    left: f32,
    top: f32,
}

const BLOBS: [Blob; 3] = [
    Blob { size: 0.82, left: 0.02, top: 0.06, color: Rgb(0xF5, 0x9E, 0x0B) },
    Blob { size: 0.62, left: 0.42, top: 0.40, color: Rgb(0x14, 0xB8, 0xA6) },
    Blob { size: 0.92, left: 0.64, top: 0.02, color: Rgb(0x8B, 0x5C, 0xF6) },
];
const BARS: [Bar; 2] = [
    Bar { width: 0.36, left: 0.24, top: 0.26 },
    Bar { width: 0.24, left: 0.30, top: 0.68 },
];
const INK: Rgb = Rgb(0x1F, 0x29, 0x37);
/// The app window: this far in from the preview's sides and top (of its width and height).
const PANE_SIDE: f32 = 0.14;
const PANE_TOP: f32 = 0.16;
const LINE: f32 = 7.0;

pub fn preview(look: &Look, dark: bool, width: f32, height: f32, p: &Palette) -> AnyElement {
    let (desk, app_fill, line, frame) = if dark {
        (Rgb(0x22, 0x31, 0x4D), Rgb(0x20, 0x20, 0x20), Rgb(0x4A, 0x4F, 0x57), Rgb(0x5A, 0x5F, 0x68))
    } else {
        (Rgb(0xB9, 0xC9, 0xE4), Rgb(0xFF, 0xFF, 0xFF), Rgb(0xC9, 0xCE, 0xD6), Rgb(0xFF, 0xFF, 0xFF))
    };
    // As the glass behind the app is drawn: milky while Windows apps are in light mode.
    let mut finish = look.finish.shown(!crate::system::system_colors().dark);
    // The blur as it would look at this size: the preview is a small part of a screen.
    let radius = match look.style {
        BlurStyle::Frost => mapping::blur_strength_to_radius(look.blur),
        // Acrylic's slider sets how milky it is.
        BlurStyle::Acrylic => {
            finish.milk = finish.milk.max((look.blur as f32 * 0.7) as u8);
            mapping::blur_strength_to_radius(mapping::BLUR_MAX) * 0.6
        }
    } * 0.7;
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
    let pane_left = width * PANE_SIDE;
    let pane_top = height * PANE_TOP;
    // A blob or a line where it sits, seen from a layer `dx`, `dy` in from the preview's corner.
    let blob_at = |blob: &Blob, dx: f32, dy: f32| -> Div {
        div()
            .absolute()
            .left(px(blob.left * width - dx))
            .top(px(blob.top * height - dy))
            .size(px(blob.size * height))
            .rounded_full()
    };
    let bar_at = |bar: &Bar, dx: f32, dy: f32| -> Div {
        div()
            .absolute()
            .left(px(bar.left * width - dx))
            .top(px(bar.top * height - dy))
            .w(px(bar.width * width))
            .h(px(LINE))
            .rounded(px(LINE / 2.0))
    };

    // The desktop: the shapes as they are.
    let mut desktop = div().absolute().top_0().left_0().size_full();
    for blob in &BLOBS {
        desktop = desktop.child(blob_at(blob, 0.0, 0.0).bg(rgba(blob.color, 1.0)));
    }
    for bar in &BARS {
        desktop = desktop.child(bar_at(bar, 0.0, 0.0).bg(rgba(INK, 0.55)));
    }

    // The app window's glass: the same shapes, softened and in the finish's colors, under the tint.
    let soft = |color: Rgb, alpha: f32| BoxShadow {
        color: Hsla::from(rgba(color, alpha)),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(radius),
        spread_radius: px(-radius * 0.35),
        inset: false,
    };
    let mut pane = div()
        .absolute()
        .left(px(pane_left))
        .right(px(pane_left))
        .top(px(pane_top))
        .bottom_0()
        .rounded_t(px(8.0))
        .overflow_hidden()
        .border_1()
        .border_b_0()
        .border_color(rgba(frame, 0.35))
        .bg(rgba(shade(desk), 1.0));
    for blob in &BLOBS {
        pane = pane.child(blob_at(blob, pane_left, pane_top).shadow(vec![soft(shade(blob.color), 1.0)]));
    }
    for bar in &BARS {
        pane = pane.child(bar_at(bar, pane_left, pane_top).shadow(vec![soft(shade(INK), 0.45)]));
    }
    let line_at = |share: f32| {
        div()
            .w(gpui::relative(share))
            .h(px(LINE))
            .rounded(px(LINE / 2.0))
            .bg(rgba(line, 1.0))
    };
    pane = pane
        .when(tint_amount > 0.0, |d| {
            d.child(div().absolute().top_0().left_0().size_full().bg(rgba(tint, tint_amount)))
        })
        // The app, faded over its glass: a title bar with its buttons, and lines of text.
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(rgba(app_fill, 1.0 - look.transparency as f32 / 100.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(22.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().w(px(48.0)).h(px(LINE)).rounded(px(LINE / 2.0)).bg(rgba(line, 1.0)))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .children((0..3).map(|_| div().size(px(6.0)).rounded_full().bg(rgba(line, 1.0)))),
                        ),
                )
                .child(
                    div()
                        .px(px(12.0))
                        .pt(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(9.0))
                        .child(line_at(0.72))
                        .child(line_at(0.55))
                        .child(line_at(0.64))
                        .child(line_at(0.4)),
                ),
        );

    div()
        .relative()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .rounded(px(10.0))
        .overflow_hidden()
        .border_1()
        .border_color(p.border)
        .bg(rgba(desk, 1.0))
        .child(desktop)
        .child(pane)
        // Only the editor's big one says what it is; a gallery of them does not need to.
        .when(width >= 320.0, |d| d.child(
            div()
                .absolute()
                .left(px(8.0))
                .bottom(px(8.0))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(5.0))
                .bg(p.card_bg)
                .text_size(px(11.0))
                .text_color(p.text)
                .child("Preview"),
        ))
        .into_any_element()
}

fn rgba(color: Rgb, alpha: f32) -> Rgba {
    Rgba {
        r: color.0 as f32 / 255.0,
        g: color.1 as f32 / 255.0,
        b: color.2 as f32 / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}
