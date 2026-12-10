//! Home: what Blurman is doing at a glance, in Guesthouse's overview layout. A card with the
//! status and Pause all; four tiles (frosted apps, auto-pause, shortcuts, presets) that open their
//! pages; the frosted apps as cards with their switches; and the apps open now that are not
//! frosted, each a click away from it.

use super::widgets::{self, glyph};
use super::window::{Message, On, Page, Shell};
use crate::rules::HotkeyAction;
use blurman_ui::app_window as ui;
use blurman_ui::components::BtnKind;
use blurman_ui::slider::slider;
use blurman_ui::{drive, Palette};
use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, AnyElement, CursorStyle, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};

/// How many of the apps open now Home suggests.
const SUGGESTIONS: usize = 6;
const SLIDER_WIDTH: f32 = 200.0;

impl Shell {
    pub(super) fn home_page(&self, on: &On, p: &Palette) -> AnyElement {
        let column = (self.content_width - 2.0 * widgets::PAGE_PAD).min(widgets::PAGE_WIDTH);
        let mut parts = vec![self.home_hero(on, p)];
        parts.extend(self.depth_card(on, p));
        parts.push(self.home_tiles(column, on, p));

        // The frosted apps (and those switched off), as cards.
        let ruled: Vec<_> = self.store.rules.iter().collect();
        if !ruled.is_empty() {
            parts.push(widgets::label(&format!("Your apps · {}", ruled.len()), p));
            let cols = if column >= 640.0 { 3 } else if column >= 420.0 { 2 } else { 1 };
            let cards = ruled
                .iter()
                .map(|rule| self.app_card(&rule.process, rule.enabled, on, p))
                .collect::<Vec<_>>();
            parts.push(div().grid().grid_cols(cols).gap(px(10.0)).children(cards).into_any_element());
        }

        // Apps open now with no rule: one click frosts them.
        let open: Vec<_> = self
            .groups
            .iter()
            .filter(|group| self.store.rule(&group.process).is_none())
            .collect();
        if !open.is_empty() {
            parts.push(widgets::label("Open now", p));
            let mut rows = Vec::new();
            for (index, group) in open.iter().take(SUGGESTIONS).enumerate() {
                let name = self.display_name(&group.process);
                drive::text(&name);
                let count = if group.windows == 1 {
                    "1 window".to_string()
                } else {
                    format!("{} windows", group.windows)
                };
                let words = if name == group.process {
                    count
                } else {
                    format!("{} · {count}", group.process)
                };
                rows.push(
                    div()
                        .w_full()
                        .py(px(9.0))
                        .when(index > 0, |d| d.border_t_1().border_color(p.border))
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(widgets::app_icon(self.icon_of(group.path.as_ref()), 28.0, p))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).truncate().child(name.clone()))
                                .child(div().text_size(px(12.0)).text_color(p.subtext).truncate().child(words)),
                        )
                        .when(group.elevated, |d| d.child(widgets::tag("Admin", p)))
                        .child(ui::button_named(
                            &format!("home-frost-{}", group.process),
                            "Frost",
                            &format!("Frost {}", group.process),
                            BtnKind::Secondary,
                            !group.elevated,
                            p,
                            on.click(Message::FrostHere(group.process.clone())),
                        ))
                        .into_any_element(),
                );
            }
            let more = open.len().saturating_sub(SUGGESTIONS);
            if more > 0 {
                rows.push(
                    div()
                        .w_full()
                        .py(px(10.0))
                        .border_t_1()
                        .border_color(p.border)
                        .flex()
                        .child(link(&format!("{more} more on the Apps page"), on.click(Message::Page(Page::Apps)), p))
                        .into_any_element(),
                );
            }
            parts.push(ui::section(None, rows, p));
        }
        widgets::page("home", parts)
    }

    /// Depth of field: one switch, and its blur and dim while it is on.
    fn depth_card(&self, on: &On, p: &Palette) -> Vec<AnyElement> {
        let depth = self.settings.depth;
        let mut cards = widgets::Cards::bare(p);
        cards.heading("Depth of field");
        cards.row(
            "Blur the windows behind",
            "The window you use stays sharp. The ones behind it go soft, more the further back they are, and come into focus when you click them.",
            Some(ui::switch(
                "depth",
                "Depth of field",
                depth.on,
                true,
                p,
                on.bool(Message::Depth),
            )),
        );
        if depth.on {
            cards.row(
                "Blur",
                "How soft each layer back gets.",
                Some(slider(
                    "depth-blur",
                    "Depth blur",
                    depth.blur as i32,
                    crate::mapping::BLUR_MIN as i32,
                    super::window::DEPTH_BLUR_MAX as i32,
                    "",
                    SLIDER_WIDTH,
                    true,
                    p,
                    on.int(Message::DepthBlur),
                )),
            );
            cards.row(
                "Dim",
                "How much darker each layer back gets.",
                Some(slider(
                    "depth-dim",
                    "Depth dim",
                    depth.dim as i32,
                    0,
                    crate::rules::DEPTH_DIM_MAX as i32,
                    "%",
                    SLIDER_WIDTH,
                    true,
                    p,
                    on.int(Message::DepthDim),
                )),
            );
        }
        cards.done()
    }

    /// The card at the top: what Blurman is doing, with Pause all or Resume, and Pick a window.
    fn home_hero(&self, on: &On, p: &Palette) -> AnyElement {
        let paused = self.store.paused;
        let auto = self.shared.auto_paused.get();
        let frosted: Vec<_> = self.store.rules.iter().filter(|rule| rule.enabled).collect();
        let windows: usize = frosted
            .iter()
            .filter_map(|rule| self.group(&rule.process))
            .map(|group| group.windows)
            .sum();
        let (state, live) = match (&auto, paused) {
            (_, true) => ("Paused", false),
            (Some(_), false) => ("Auto-paused", false),
            (None, false) => ("Running", true),
        };
        let (title, words) = match (&auto, paused, frosted.len()) {
            (_, true, _) => (
                "Every app is back to normal".to_string(),
                "Your rules are kept. Resume to frost them again.".to_string(),
            ),
            (Some(reason), false, _) => (
                "Taking a break".to_string(),
                format!("{reason}. Apps frost again once that ends."),
            ),
            (None, false, 0) => (
                "Nothing frosted yet".to_string(),
                "Frost an app below, or pick a window on screen to put glass behind it.".to_string(),
            ),
            (None, false, 1) => (
                "Frosting 1 app".to_string(),
                "New windows of it are faded the moment they open.".to_string(),
            ),
            (None, false, many) => (
                format!("Frosting {many} apps"),
                "New windows of these apps are faded the moment they open.".to_string(),
            ),
        };
        drive::text(&title);
        // The look of the app picked last, or of the first frosted one, or the default.
        let look = self
            .selected_rule()
            .or(frosted.first().copied())
            .map(|rule| rule.look)
            .unwrap_or_default();
        let pills = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(pill(state, Some(if live { p.green } else { p.subtext }), if live { p.green_bg } else { p.surface0 }, p))
            .when(windows > 0 && !paused, |d| {
                d.child(pill(
                    &if windows == 1 { "1 window frosted".to_string() } else { format!("{windows} windows frosted") },
                    None,
                    p.surface0,
                    p,
                ))
            });
        div()
            .w_full()
            .rounded(px(12.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .p(px(18.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(22.0))
            .child(super::preview::preview(&look, self.dark(), 300.0, 168.0, p))
            .child(
                div()
                    .flex_1()
                    .min_w(px(260.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(pills)
                    .child(div().text_size(px(24.0)).font_weight(FontWeight::BOLD).text_color(p.text).child(title))
                    .child(div().text_size(px(13.0)).line_height(px(19.0)).text_color(p.subtext).child(words))
                    .child(
                        div()
                            .pt(px(4.0))
                            .flex()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(widgets::glyph_button(
                                "home-pause",
                                if paused { '\u{E768}' } else { '\u{E769}' },
                                if paused { "Resume" } else { "Pause all" },
                                if paused { BtnKind::Primary } else { BtnKind::Secondary },
                                true,
                                p,
                                on.click(Message::TogglePause),
                            ))
                            .child(widgets::glyph_button(
                                "home-pick",
                                '\u{E7C9}',
                                "Pick a window",
                                if paused { BtnKind::Secondary } else { BtnKind::Primary },
                                true,
                                p,
                                on.click(Message::PickWindow),
                            )),
                    ),
            )
            .into_any_element()
    }

    /// Four tiles, Guesthouse's: frosted apps, auto-pause, shortcuts and presets. Each opens its page.
    fn home_tiles(&self, column: f32, on: &On, p: &Palette) -> AnyElement {
        let frosted = self.store.rules.iter().filter(|rule| rule.enabled).count();
        let off = self.store.rules.len() - frosted;
        let auto = &self.settings.auto_pause;
        let mut when = Vec::new();
        if auto.battery_saver {
            when.push("battery saver".to_string());
        }
        if auto.quiet {
            when.push("do not disturb".to_string());
        }
        if auto.schedule {
            when.push(format!("{}–{}", auto.from, auto.until));
        }
        let hotkeys = &self.settings.hotkeys;
        let pause_keys = hotkeys.get(HotkeyAction::Pause);
        let presets = &self.settings.presets;
        let tiles = [
            (
                "Frosted",
                if frosted == 1 { "1 app".to_string() } else { format!("{frosted} apps") },
                if off > 0 { format!("{off} switched off") } else { "Every rule is on".to_string() },
                Page::Apps,
            ),
            (
                "Auto-pause",
                match self.shared.auto_paused.get() {
                    Some(_) => "Pausing now".to_string(),
                    None if when.is_empty() => "Off".to_string(),
                    None => "Ready".to_string(),
                },
                if when.is_empty() { "Never on its own".to_string() } else { capitalise(&when.join(" · ")) },
                Page::AutoPause,
            ),
            (
                "Shortcuts",
                if hotkeys.enabled { "On".to_string() } else { "Off".to_string() },
                if hotkeys.enabled && !pause_keys.is_empty() {
                    format!("{pause_keys} pauses")
                } else {
                    "Keys that work from any app".to_string()
                },
                Page::Shortcuts,
            ),
            (
                "Presets",
                if presets.len() == 1 { "1 look".to_string() } else { format!("{} looks", presets.len()) },
                presets
                    .iter()
                    .take(3)
                    .map(|preset| preset.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                Page::Presets,
            ),
        ];
        let cols = if column >= 640.0 { 4 } else { 2 };
        let hover = p.hover_bg;
        div()
            .grid()
            .grid_cols(cols)
            .gap(px(10.0))
            .children(tiles.into_iter().map(|(label, value, words, page)| {
                drive::text(&value);
                let press = drive::pressable(&format!("{label} tile"), true, on.click(Message::Page(page)));
                div()
                    .id(SharedString::from(format!("tile-{label}")))
                    .min_w_0()
                    .rounded(px(12.0))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.border)
                    .px(px(16.0))
                    .py(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover))
                    .on_click(move |e, w, cx| press(e, w, cx))
                    .child(div().text_size(px(12.0)).text_color(p.subtext).child(label))
                    .child(div().text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).truncate().child(value))
                    .child(div().text_size(px(12.0)).text_color(p.subtext).truncate().child(words))
            }))
            .into_any_element()
    }

    /// A frosted app as a card: its icon, its name, how it is doing, and its switch. Opens it.
    fn app_card(&self, process: &str, enabled: bool, on: &On, p: &Palette) -> AnyElement {
        let name = self.display_name(process);
        let group = self.group(process);
        let words = match group {
            Some(group) if group.elevated => "Runs as administrator".to_string(),
            Some(group) if group.windows == 1 => "1 window open".to_string(),
            Some(group) => format!("{} windows open", group.windows),
            None => "Not running".to_string(),
        };
        drive::text(&name);
        let press = drive::pressable(&format!("Open {process}"), true, on.click(Message::OpenApp(process.to_string())));
        let hover = p.hover_bg;
        let target = process.to_string();
        div()
            .id(SharedString::from(format!("card-{process}")))
            .min_w_0()
            .rounded(px(12.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .p(px(12.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover))
            .on_click(move |e, w, cx| press(e, w, cx))
            .child(widgets::app_icon(self.icon_for(process), 32.0, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(name))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(12.0))
                            .text_color(p.subtext)
                            .child(div().size(px(6.0)).rounded_full().bg(if enabled { p.green } else { p.muted }))
                            .child(div().truncate().child(words)),
                    ),
            )
            .child(ui::switch(
                &format!("home-switch-{process}"),
                &format!("Frost {process}"),
                enabled,
                true,
                p,
                on.bool(move |on| Message::Enabled(target.clone(), on)),
            ))
            .into_any_element()
    }
}

/// A rounded label with an optional dot before it.
fn pill(text: &str, dot: Option<gpui::Rgba>, bg: gpui::Rgba, p: &Palette) -> gpui::Div {
    drive::text(text);
    div()
        .h(px(26.0))
        .px(px(10.0))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(dot.unwrap_or(p.subtext))
        .when_some(dot, |d, color| d.child(div().size(px(7.0)).rounded_full().bg(color)))
        .child(text.to_string())
}

/// Words in the accent colour that do something when clicked.
fn link(
    text: &str,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    p: &Palette,
) -> AnyElement {
    let press = drive::pressable(text, true, on_click);
    div()
        .id(SharedString::from(format!("link-{text}")))
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.accent)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.underline())
        .on_click(move |e, w, cx| press(e, w, cx))
        .child(text.to_string())
        .child(glyph('\u{E76C}', 10.0))
        .into_any_element()
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
