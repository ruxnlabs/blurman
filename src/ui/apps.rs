//! The Apps page: every app in one list (frosted first, then switched off, then the rest of what
//! is open), and the picked app's glass: a live preview, then Look, Finish and Behavior.

use super::widgets::{self, glyph, Cards, Tone};
use super::window::{Entry, Message, Naming, On, Shell, Tab, FOCUSES, TINTS};
use crate::mapping::{self, BlurStyle, TintSource};
use crate::rules::Rule;
use blurman_ui::app_window::{self as ui, MenuItem};
use blurman_ui::components::BtnKind;
use blurman_ui::slider::slider;
use blurman_ui::{drive, Palette};
use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, AnyElement, Context, CursorStyle, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
};
use std::sync::atomic::Ordering;

/// The app list's width beside the editor.
const LIST_WIDTH: f32 = 340.0;
/// The widest the editor gets.
const EDITOR_WIDTH: f32 = 760.0;
const SLIDER_WIDTH: f32 = 200.0;

impl Shell {
    pub(super) fn apps_page(
        &mut self,
        one_pane: bool,
        on: &On,
        p: &Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = div()
            .flex()
            .items_end()
            .justify_between()
            .gap(px(16.0))
            .child(div().flex_1().min_w_0().child(widgets::page_header(
                "Apps",
                "Frosted apps first, then the ones you switched off, then everything else that is open.",
                p,
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .child(widgets::field(&self.inputs.search, "Search apps", 220.0, p, cx))
                    .child(widgets::glyph_button(
                        "pick-window",
                        '\u{E7C9}',
                        "Pick a window",
                        BtnKind::Secondary,
                        true,
                        p,
                        on.click(Message::PickWindow),
                    )),
            );

        // The list and the editor scroll on their own, so an app picked far down the list still
        // has its sliders in view.
        let scroll = |id: &'static str, content: AnyElement| {
            div()
                .id(id)
                .h_full()
                .overflow_y_scroll()
                .child(div().pb(px(28.0)).child(content))
        };
        let panes = if one_pane {
            // A narrow window shows one at a time: the list, or the picked app with a way back.
            if self.selected.is_some() {
                let back = widgets::glyph_button(
                    "back",
                    '\u{E72B}',
                    "All apps",
                    BtnKind::Ghost,
                    true,
                    p,
                    on.click(Message::Back),
                );
                let editor = self.editor(on, p, cx);
                div().flex_1().min_h_0().child(
                    scroll(
                        "editor",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .pr(px(12.0))
                            .child(div().flex().child(back))
                            .child(editor)
                            .into_any_element(),
                    )
                    .w_full(),
                )
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .child(scroll("list", self.app_list(on, p)).w_full())
            }
        } else {
            let editor = self.editor(on, p, cx);
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(24.0))
                .child(
                    scroll("list", self.app_list(on, p))
                        .w(px(LIST_WIDTH))
                        .flex_shrink_0(),
                )
                .child(
                    scroll("editor", div().pr(px(12.0)).child(editor).into_any_element())
                        .flex_1()
                        .min_w_0(),
                )
        };
        div()
            .size_full()
            .px(px(28.0))
            .pt(px(18.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(header)
            .child(panes)
            .into_any_element()
    }

    /// The apps, in a card: a heading over each part that has any.
    fn app_list(&self, on: &On, p: &Palette) -> AnyElement {
        let lists = self.entries();
        let mut parts: Vec<AnyElement> = Vec::new();
        for (label, entries) in ["Frosted", "Switched off", "Open now"].into_iter().zip(lists.iter()) {
            if entries.is_empty() {
                continue;
            }
            let heading = format!("{label} · {}", entries.len());
            drive::text(&heading);
            parts.push(
                div()
                    .px(px(8.0))
                    .pt(px(12.0))
                    .pb(px(4.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.subtext)
                    .child(heading)
                    .into_any_element(),
            );
            for entry in entries {
                parts.push(self.list_row(entry, on, p));
            }
        }
        if parts.is_empty() {
            let words = format!("No open app or rule matches “{}”.", self.search.trim());
            parts.push(
                div()
                    .px(px(8.0))
                    .py(px(20.0))
                    .child(ui::caption(&words, p))
                    .into_any_element(),
            );
        }
        div()
            .w_full()
            .rounded(px(12.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .p(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(parts)
            .into_any_element()
    }

    fn list_row(&self, entry: &Entry, on: &On, p: &Palette) -> AnyElement {
        let selected = self
            .selected
            .as_ref()
            .is_some_and(|process| process.eq_ignore_ascii_case(&entry.process));
        let press = drive::pressable(&entry.process, true, on.click(Message::Select(entry.process.clone())));
        drive::text(&entry.subtitle);
        let hover = p.hover_bg;
        let process = entry.process.clone();
        div()
            .id(SharedString::from(format!("app-{}", entry.process)))
            .w_full()
            .min_h(px(52.0))
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(if selected { p.accent } else { gpui::rgba(0x00000000) })
            .when(selected, |d| d.bg(p.accent_bg))
            .when(!selected, |d| d.hover(move |s| s.bg(hover)))
            .cursor(CursorStyle::PointingHand)
            .on_click(move |e, w, cx| press(e, w, cx))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(widgets::app_icon(self.icon_of(entry.path.as_ref()), 32.0, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(p.text)
                            .truncate()
                            .child(entry.process.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.subtext)
                            .truncate()
                            .child(entry.subtitle.clone()),
                    ),
            )
            .when(entry.elevated, |d| d.child(widgets::tag("Admin", p)))
            .when_some(entry.enabled, |d, enabled| {
                d.child(ui::switch(
                    &format!("frost-{process}"),
                    &format!("Frost {process}"),
                    enabled,
                    true,
                    p,
                    on.bool(move |on| Message::Enabled(process.clone(), on)),
                ))
            })
            .into_any_element()
    }

    /// The picked app: what it is, and its glass, or a way to frost it.
    fn editor(&self, on: &On, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some(process) = self.selected.clone() else {
            return widgets::empty_note(
                '\u{E71D}',
                "Pick an app",
                "Choose an app on the left to frost it or change its glass.",
                p,
            );
        };
        let group = self.group(&process);
        let detail = match group {
            Some(group) if group.windows == 1 => format!("{} · 1 window open", group.process),
            Some(group) => format!("{} · {} windows open", group.process, group.windows),
            None => format!("{process} · not running"),
        };
        let rule = self.store.rule(&process);
        drive::text(&process);
        let toggle = rule.map(|rule| {
            let target = process.clone();
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .text_size(px(13.0))
                .child(if rule.enabled { "Frosted" } else { "Off" })
                .child(ui::switch(
                    "frost-selected",
                    &format!("Frost {process}"),
                    rule.enabled,
                    true,
                    p,
                    on.bool(move |on| Message::Enabled(target.clone(), on)),
                ))
        });
        let header = div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .child(widgets::app_icon(
                self.icon_of(group.and_then(|group| group.path.as_ref())),
                48.0,
                p,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .truncate()
                            .child(process.clone()),
                    )
                    .child(ui::caption(&detail, p)),
            )
            .children(toggle)
            .into_any_element();

        let elevated = group.is_some_and(|group| group.elevated);
        let Some(rule) = rule else {
            let mut parts = vec![header];
            if elevated {
                parts.push(widgets::notice(
                    "Runs as administrator",
                    "Blurman can frost it only while Blurman runs as administrator too.",
                    Tone::Warning,
                    p,
                ));
            }
            drive::text("Not frosted");
            let words = format!(
                "Frost it to fade its windows and put glass behind them. New {process} windows get the same look as they open."
            );
            parts.push(ui::section(
                None,
                vec![div()
                    .py(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("Not frosted"),
                    )
                    .child(ui::words(&words, p))
                    .child(div().flex().child(ui::button(
                        "frost",
                        &format!("Frost {process}"),
                        BtnKind::Primary,
                        !elevated,
                        p,
                        on.click(Message::Frost(process.clone())),
                    )))
                    .child(ui::caption("You can change its look right after.", p))
                    .into_any_element()],
                p,
            ));
            return column(parts);
        };

        let mut parts = vec![header];
        // Why a frosted app may not look frosted right now.
        if elevated {
            parts.push(widgets::notice(
                "Runs as administrator",
                "Blurman can frost it only while Blurman runs as administrator too.",
                Tone::Warning,
                p,
            ));
        } else if rule.enabled && group.is_some_and(|group| group.fullscreen) {
            parts.push(widgets::notice(
                "Fullscreen",
                "Blurman leaves a window that covers the screen alone. It frosts again when it stops.",
                Tone::Warning,
                p,
            ));
        }
        parts.push(super::preview::preview(&rule.look, self.dark(), p));
        let tab = match self.tab {
            Tab::Look => 0,
            Tab::Finish => 1,
            Tab::Behavior => 2,
        };
        parts.push(
            div()
                .flex()
                .child(ui::choices(
                    "tabs",
                    "Tab",
                    &["Look", "Finish", "Behavior"],
                    tab,
                    true,
                    p,
                    on.index(|index| {
                        Message::Tab(match index {
                            0 => Tab::Look,
                            1 => Tab::Finish,
                            _ => Tab::Behavior,
                        })
                    }),
                ))
                .into_any_element(),
        );
        let mut cards = Cards::bare(p);
        match self.tab {
            Tab::Look => self.look_rows(&mut cards, rule, on, p),
            Tab::Finish => self.finish_rows(&mut cards, rule, on, p),
            Tab::Behavior => self.behavior_rows(&mut cards, rule, on, p, cx),
        }
        parts.extend(cards.done());
        parts.push(
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(ui::button(
                    "remove-rule",
                    "Remove rule…",
                    BtnKind::Secondary,
                    true,
                    p,
                    on.click(Message::AskDelete),
                ))
                .child(ui::caption(&format!("{process} goes back to normal. Blurman asks first."), p))
                .into_any_element(),
        );
        column(parts)
    }

    fn look_rows(&self, cards: &mut Cards, rule: &Rule, on: &On, p: &Palette) {
        let look = rule.look;
        // Where this PC cannot draw the adjustable blur (Windows 10), Frost is system acrylic
        // too, and its slider sets how milky the glass is.
        let fallback = self.shared.fallback.load(Ordering::SeqCst);
        let acrylic = look.style == BlurStyle::Acrylic || fallback;
        cards.row_under(
            "Glass",
            if fallback {
                "This PC cannot draw adjustable blur, so both use Windows' own milky glass."
            } else {
                "Frost blurs what is behind the app. Acrylic is Windows' own milky glass."
            },
            div()
                .flex()
                .child(ui::choices(
                    "glass",
                    "Glass",
                    &["Frost", "Acrylic"],
                    if look.style == BlurStyle::Acrylic { 1 } else { 0 },
                    true,
                    p,
                    on.index(|index| {
                        Message::Style(if index == 1 { BlurStyle::Acrylic } else { BlurStyle::Frost })
                    }),
                ))
                .into_any_element(),
        );
        cards.row(
            "Transparency",
            "How much shows through. Text fades too, so it stops at 70%.",
            Some(slider(
                "transparency",
                "Transparency",
                look.transparency as i32,
                mapping::TRANSPARENCY_MIN as i32,
                mapping::TRANSPARENCY_MAX as i32,
                "%",
                SLIDER_WIDTH,
                true,
                p,
                on.int(Message::Transparency),
            )),
        );
        let blur_name = if acrylic { "Milkiness" } else { "Blur" };
        cards.row(
            blur_name,
            if acrylic {
                "How milky the acrylic is."
            } else {
                "How soft what shows through is."
            },
            Some(slider(
                "blur",
                blur_name,
                look.blur as i32,
                mapping::BLUR_MIN as i32,
                mapping::BLUR_MAX as i32,
                "",
                SLIDER_WIDTH,
                true,
                p,
                on.int(Message::Blur),
            )),
        );
        // The preset this look is, if any; otherwise the drop-down says it is the app's own.
        let presets = &self.settings.presets;
        let current = presets.iter().position(|preset| preset.look == look);
        let open = self.menu == Some("preset");
        let shown = current
            .map(|index| presets[index].name.clone())
            .unwrap_or_else(|| "Your own look".to_string());
        drive::text(&format!("choice: Preset = {shown}"));
        let items = presets
            .iter()
            .enumerate()
            .map(|(index, preset)| {
                let on = on.clone();
                MenuItem::new(preset.name.clone(), move |_, window, cx| {
                    on.send(Message::Preset(index), window, cx)
                })
                .checked(current == Some(index))
            })
            .collect::<Vec<_>>();
        let button = div()
            .id("preset-button")
            .h(px(30.0))
            .min_w(px(180.0))
            .max_w(px(260.0))
            .px(px(10.0))
            .rounded(px(7.0))
            .bg(p.surface0)
            .border_1()
            .border_color(if open { p.accent } else { p.border_strong })
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(12.5))
            .text_color(if current.is_some() { p.text } else { p.subtext })
            .child(div().flex_1().min_w_0().truncate().child(shown))
            .child(div().text_size(px(10.0)).text_color(p.subtext).child("▾"));
        let enabled = !presets.is_empty();
        cards.row(
            "Preset",
            "Start from a saved look, or save this one to use on other apps.",
            Some(widgets::hstack(vec![
                ui::menu("preset", "Preset", button, items, open, enabled, p, on.menu("preset")),
                ui::button(
                    "save-preset",
                    "Save as preset…",
                    BtnKind::Secondary,
                    true,
                    p,
                    on.click(Message::AskName(Naming::Save)),
                ),
            ])),
        );
    }

    fn finish_rows(&self, cards: &mut Cards, rule: &Rule, on: &On, p: &Palette) {
        let finish = rule.look.finish;
        let source = TINTS
            .iter()
            .position(|source| *source == finish.tint_source)
            .unwrap_or(0);
        let mut tint_controls = vec![ui::dropdown(
            "tint-source",
            "Tint",
            &["Your color".to_string(), "Windows theme".to_string(), "Accent color".to_string()],
            source,
            true,
            self.menu == Some("tint-source"),
            p,
            on.menu("tint-source"),
            on.index(Message::TintSource),
        )];
        if finish.tint_source == TintSource::Custom {
            let press = drive::pressable("Pick the tint color", true, on.click(Message::AskTint));
            tint_controls.push(
                div()
                    .id("tint-color")
                    .size(px(30.0))
                    .rounded(px(7.0))
                    .bg(p.surface0)
                    .border_1()
                    .border_color(p.border_strong)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.opacity(0.88))
                    .on_click(move |e, w, cx| press(e, w, cx))
                    .child(
                        div()
                            .size(px(18.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(super::window::rgb(finish.tint)),
                    )
                    .into_any_element(),
            );
        }
        // Acrylic is Windows' own glass: it takes the tint's color and nothing else on this tab.
        let plain = rule.look.style == BlurStyle::Acrylic || self.shared.fallback.load(Ordering::SeqCst);
        if plain {
            cards.add(
                div()
                    .py(px(10.0))
                    .child(widgets::warning(
                        "Acrylic uses only the tint's color. Saturation, milk, contrast and grain need Frost, on the Look tab.",
                        p,
                    ))
                    .into_any_element(),
            );
        }
        cards.row(
            "Tint",
            "A color laid over the glass: one you pick, or the Windows theme or accent color.",
            Some(widgets::hstack(tint_controls)),
        );
        let level = |id: &str, name: &str, value: u8, min: u8, max: u8, unit: &str, make: fn(i32) -> Message| {
            slider(
                id,
                name,
                value as i32,
                min as i32,
                max as i32,
                unit,
                SLIDER_WIDTH,
                true,
                p,
                on.int(make),
            )
        };
        cards.row(
            "Tint amount",
            "How much of the color shows. None at 0.",
            Some(level("tint-amount", "Tint amount", finish.tint_amount, 0, mapping::TINT_MAX, "%", Message::TintAmount)),
        );
        cards.row(
            "Saturation",
            "Grey at 0, as it is at 100, vivid at 200.",
            Some(level(
                "saturation",
                "Saturation",
                finish.saturation,
                mapping::SATURATION_MIN,
                mapping::SATURATION_MAX,
                "",
                Message::Saturation,
            )),
        );
        cards.row(
            "Milk",
            "Lifts what shows through to a bright, milky glass and keeps its color, for apps in light mode.",
            Some(level("milk", "Milk", finish.milk, 0, mapping::MILK_MAX, "", Message::Milk)),
        );
        cards.row(
            "Adapt to light mode",
            "While Windows apps are in light mode, glass with no milk of its own is shown milky, so a light app does not turn grey. Turn it off for an app that stays dark.",
            Some(ui::switch(
                "adapt-light",
                "Adapt to light mode",
                finish.adapt_light,
                true,
                p,
                on.bool(Message::AdaptLight),
            )),
        );
        cards.row(
            "Contrast",
            "Punchier glass.",
            Some(level("contrast", "Contrast", finish.contrast, 0, mapping::CONTRAST_MAX, "", Message::Contrast)),
        );
        cards.row(
            "Grain",
            "Fine noise, like real frosted glass. It shows on the app, not in the preview.",
            Some(level("grain", "Grain", finish.grain, 0, mapping::GRAIN_MAX, "", Message::Grain)),
        );
    }

    fn behavior_rows(&self, cards: &mut Cards, rule: &Rule, on: &On, p: &Palette, cx: &mut Context<Self>) {
        let focus = FOCUSES.iter().position(|focus| *focus == rule.focus).unwrap_or(0);
        cards.row_under(
            "While you use it",
            "Lighter or solid while the app has focus, fading back to frosted when you move on.",
            div()
                .flex()
                .child(ui::choices(
                    "focus",
                    "While you use it",
                    &["Same", "Lighter", "Solid"],
                    focus,
                    true,
                    p,
                    on.index(Message::Focus),
                ))
                .into_any_element(),
        );
        let chips = |id: &str, titles: &[String], remove: fn(usize) -> Message, verb: &str| -> AnyElement {
            let items = titles
                .iter()
                .enumerate()
                .map(|(index, title)| {
                    let press = drive::pressable(&format!("{verb} {title}"), true, on.click(remove(index)));
                    let hover = p.hover_bg;
                    div()
                        .id(SharedString::from(format!("{id}-{index}")))
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .bg(p.surface0)
                        .border_1()
                        .border_color(p.border_strong)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.5))
                        .text_color(p.text)
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .on_click(move |e, w, cx| press(e, w, cx))
                        .child(title.clone())
                        .child(glyph('\u{E711}', 10.0).text_color(p.subtext))
                        .into_any_element()
                })
                .collect::<Vec<_>>();
            widgets::hstack(items)
        };
        let adder = |input: &gpui::Entity<blurman_ui::text_input::TextInput>,
                     label: &str,
                     add: Message,
                     cx: &mut Context<Self>|
         -> AnyElement {
            widgets::hstack(vec![
                widgets::field(input, label, 180.0, p, cx),
                ui::button(
                    &format!("add-{}", label.to_lowercase().replace(' ', "-")),
                    "Add",
                    BtnKind::Secondary,
                    true,
                    p,
                    on.click(add),
                ),
            ])
        };
        let only = (
            chips("only", &rule.only_titles, Message::RemoveOnly, "Stop limiting to"),
            adder(&self.inputs.only, "Title for only these windows", Message::AddOnly, cx),
        );
        let skip = (
            chips("skip", &rule.skip_titles, Message::RemoveSkip, "Stop skipping"),
            adder(&self.inputs.skip, "Title to skip", Message::AddSkip, cx),
        );
        cards.row_with(
            "Only these windows",
            "Frost only windows whose title has one of these words. Empty frosts every window. * stands for anything, and | goes between several.",
            under(only.0, only.1, !rule.only_titles.is_empty()),
            None,
        );
        cards.row_with(
            "Skip these windows",
            "Leave windows with these words in their title solid, like every Chrome window except YouTube. Titles are checked again as they change.",
            under(skip.0, skip.1, !rule.skip_titles.is_empty()),
            None,
        );
    }
}

/// A title list's chips (if it has any) over the field that adds more.
fn under(chips: AnyElement, adder: AnyElement, any: bool) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .when(any, |d| d.child(chips))
        .child(adder)
        .into_any_element()
}

/// The editor's parts, one under the other, no wider than it gets.
fn column(parts: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .max_w(px(EDITOR_WIDTH))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .children(parts)
        .into_any_element()
}
