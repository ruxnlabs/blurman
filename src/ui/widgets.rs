//! What Blurman's pages are made of, on top of blurman-ui's parts (Guesthouse's look): a page that
//! scrolls, cards of setting rows ([`Cards`]), Segoe Fluent Icons glyphs, an app's icon, notices,
//! and a note across an empty page. (After Espalier's `ui/widgets.rs`.)
//!
//! Every page draws with these and `blurman_ui::app_window` (aliased `ui`): `ui::button`,
//! `ui::switch`, `ui::choices`, `ui::dropdown`, `ui::menu`, `ui::dialog`, `ui::caption`; and
//! `blurman_ui::text_input` for a one-line field and `blurman_ui::slider` for a slider.

use std::sync::Arc;

use blurman_ui::app_window as ui;
use blurman_ui::components::BtnKind;
use blurman_ui::drive;
use blurman_ui::Palette;
use gpui::prelude::FluentBuilder;
use gpui::{
    div, img, px, AnyElement, App, ClickEvent, CursorStyle, Div, FontWeight, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window,
};

/// The family Windows' icons are drawn in.
pub const ICONS: &str = "Segoe Fluent Icons";

/// The widest a page's column gets (Shellman's Settings), centred in the space beside the sidebar.
pub const PAGE_WIDTH: f32 = 820.0;
/// Room either side of a page's column.
pub const PAGE_PAD: f32 = 32.0;

/// A Segoe Fluent Icons glyph, `size` pixels high. Give it a colour with `.text_color(…)`.
pub fn glyph(code: char, size: f32) -> Div {
    div()
        .flex_shrink_0()
        .font_family(ICONS)
        .text_size(px(size))
        .line_height(px(size))
        .flex()
        .items_center()
        .justify_center()
        .child(code.to_string())
}

/// A page: it scrolls, its parts in a column at most [`PAGE_WIDTH`] wide, centred.
/// `id` keeps its scroll position apart from other pages'.
pub fn page(id: &'static str, parts: Vec<AnyElement>) -> AnyElement {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .max_w(px(PAGE_WIDTH + 2.0 * PAGE_PAD))
                .mx_auto()
                .px(px(PAGE_PAD))
                .pt(px(20.0))
                .pb(px(36.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .children(parts),
        )
        .into_any_element()
}

/// A page's title, and a line under it if `words` has any.
pub fn page_header(title: &str, words: &str, p: &Palette) -> AnyElement {
    if words.is_empty() {
        return ui::page_title(title, p);
    }
    drive::text(words);
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pb(px(4.0))
        .child(ui::page_title(title, p))
        .child(
            div()
                .text_size(px(13.0))
                .line_height(px(19.0))
                .text_color(p.subtext)
                .child(words.to_string()),
        )
        .into_any_element()
}

/// A small uppercase label over a card or a grid (Shellman's group label).
pub fn label(text: &str, p: &Palette) -> AnyElement {
    drive::text(text);
    div()
        .px(px(12.0))
        .pt(px(4.0))
        .mb(px(-8.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.muted)
        .child(text.to_uppercase())
        .into_any_element()
}

/// The rows of a page, gathered into cards: a heading starts a new card.
pub struct Cards<'a> {
    p: &'a Palette,
    parts: Vec<AnyElement>,
    heading: Option<String>,
    rows: Vec<AnyElement>,
}

impl<'a> Cards<'a> {
    /// A page with this title (and the line under it, if any).
    pub fn new(title: &str, words: &str, p: &'a Palette) -> Self {
        Cards {
            p,
            parts: vec![page_header(title, words, p)],
            heading: None,
            rows: Vec::new(),
        }
    }

    /// Cards with no title over them (a part of a page).
    pub fn bare(p: &'a Palette) -> Self {
        Cards {
            p,
            parts: Vec::new(),
            heading: None,
            rows: Vec::new(),
        }
    }

    fn first(&self) -> bool {
        self.rows.is_empty() && self.heading.is_none()
    }

    /// A setting row: its title and the words under it, something on its right.
    pub fn row(&mut self, title: &str, words: &str, right: Option<AnyElement>) {
        let first = self.first();
        self.rows
            .push(ui::row(title, Some(words), right, first, self.p));
    }

    /// A row with something more under its words (title chips, a problem, two time fields).
    pub fn row_with(&mut self, title: &str, words: &str, under: AnyElement, right: Option<AnyElement>) {
        let first = self.first();
        self.rows
            .push(row_with(title, words, under, right, first, self.p));
    }

    /// A row whose control is too wide to sit beside its words (a row of choices): the control
    /// goes under them.
    pub fn row_under(&mut self, title: &str, words: &str, control: AnyElement) {
        let first = self.first();
        self.rows
            .push(row_with(title, words, control, None, first, self.p));
    }

    /// Something else in the current card.
    pub fn add(&mut self, element: AnyElement) {
        self.rows.push(element);
    }

    /// Something between the cards, outside any (a notice, a button bar).
    pub fn between(&mut self, element: AnyElement) {
        self.flush();
        self.parts.push(element);
    }

    /// The next rows go into a new card with this heading.
    pub fn heading(&mut self, heading: &str) {
        self.flush();
        self.heading = Some(heading.to_string());
    }

    fn flush(&mut self) {
        if !self.rows.is_empty() || self.heading.is_some() {
            let rows = std::mem::take(&mut self.rows);
            self.parts
                .push(ui::section(self.heading.take().as_deref(), rows, self.p));
        }
    }

    pub fn done(mut self) -> Vec<AnyElement> {
        self.flush();
        self.parts
    }
}

/// A setting row with something under its words. `first`: the first in its card.
pub fn row_with(
    title: &str,
    words: &str,
    under: AnyElement,
    right: Option<AnyElement>,
    first: bool,
    p: &Palette,
) -> AnyElement {
    drive::text(title);
    for line in words.lines() {
        drive::text(line);
    }
    let left = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text)
                .child(title.to_string()),
        )
        .when(!words.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .text_color(p.subtext)
                    .child(words.to_string()),
            )
        })
        .child(div().pt(px(8.0)).child(under));
    div()
        .w_full()
        .min_h(px(52.0))
        .py(px(10.0))
        .when(!first, |d| d.border_t_1().border_color(p.border))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(left)
        .children(right.map(|r| {
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(r)
        }))
        .into_any_element()
}

/// Things side by side.
pub fn hstack(items: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .children(items)
        .into_any_element()
}

/// A button with an icon before its words.
pub fn glyph_button(
    id: &str,
    icon: char,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    p: &Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let press = drive::pressable(label, enabled, on_click);
    let (bg, fg, border) = match (kind, enabled) {
        (_, false) => (p.surface0, p.muted, p.border),
        (BtnKind::Primary, true) => (p.accent, p.on_accent, p.accent),
        (BtnKind::Secondary, true) => (p.surface0, p.text, p.border_strong),
        (BtnKind::Danger, true) => (p.red_bg, p.red, p.red),
        (BtnKind::Ghost, true) => (
            gpui::rgba(0x00000000),
            p.subtext,
            gpui::rgba(0x00000000),
        ),
    };
    let mut btn = div()
        .id(SharedString::from(id.to_owned()))
        .flex_shrink_0()
        .h(px(30.0))
        .px(px(11.0))
        .rounded(px(7.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .whitespace_nowrap()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(glyph(icon, 13.0))
        .child(label.to_string());
    if enabled {
        btn = btn
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.88))
            .on_click(move |e, w, cx| press(e, w, cx));
    }
    btn.into_any_element()
}

/// How a notice reads: news, a warning, or something that went wrong.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Warning,
}

/// A notice: a title in bold if it has one, and its words, on a tint.
pub fn notice(title: &str, text: &str, tone: Tone, p: &Palette) -> AnyElement {
    drive::text(title);
    drive::text(text);
    let (fg, bg) = match tone {
        Tone::Info => (p.accent, p.accent_bg),
        Tone::Warning => (p.amber, p.amber_bg),
    };
    div()
        .w_full()
        .min_w_0()
        .rounded(px(9.0))
        .bg(bg)
        .border_1()
        .border_color(fg)
        .px(px(12.0))
        .py(px(9.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .text_size(px(12.5))
        .line_height(px(18.0))
        .text_color(p.text)
        .when(!title.is_empty(), |d| {
            d.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_string()),
            )
        })
        .child(text.to_string())
        .into_any_element()
}

/// Words in the caution colour, for a problem a row has.
pub fn warning(text: &str, p: &Palette) -> AnyElement {
    drive::text(text);
    div()
        .text_size(px(12.0))
        .line_height(px(17.0))
        .text_color(p.amber)
        .child(text.to_string())
        .into_any_element()
}

/// A little label in a tint ("Admin").
pub fn tag(text: &str, p: &Palette) -> AnyElement {
    drive::text(text);
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(5.0))
        .bg(p.amber_bg)
        .border_1()
        .border_color(p.amber)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.amber)
        .child(text.to_string())
        .into_any_element()
}

/// The exe's own icon, or a plain tile where it has none.
pub fn app_icon(icon: Option<Arc<gpui::Image>>, size: f32, p: &Palette) -> AnyElement {
    match icon {
        Some(image) => img(image)
            .size(px(size))
            .flex_shrink_0()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => div()
            .size(px(size))
            .flex_shrink_0()
            .rounded(px(size / 4.0))
            .bg(p.surface0)
            .border_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.subtext)
            .child(glyph('\u{E71D}', (size / 2.0).round()))
            .into_any_element(),
    }
}

/// A short note across an empty page or pane.
pub fn empty_note(icon: char, heading: &str, words: &str, p: &Palette) -> AnyElement {
    drive::text(heading);
    drive::text(words);
    div()
        .w_full()
        .py(px(48.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .child(glyph(icon, 36.0).text_color(p.muted))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(heading.to_string()),
        )
        .child(
            div()
                .max_w(px(380.0))
                .text_center()
                .text_size(px(12.5))
                .line_height(px(18.0))
                .text_color(p.subtext)
                .child(words.to_string()),
        )
        .into_any_element()
}

/// A one-line text field, `width` pixels wide.
pub fn field(
    input: &gpui::Entity<blurman_ui::text_input::TextInput>,
    label: &str,
    width: f32,
    p: &Palette,
    cx: &mut App,
) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .child(blurman_ui::text_input::field(input, label, p, cx))
        .into_any_element()
}
