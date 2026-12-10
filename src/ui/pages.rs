//! Presets, Shortcuts, Auto-pause and Settings: setting rows in cards, as Guesthouse has them.

use super::widgets::{self, Cards, Tone};
use super::window::{Message, Naming, On, Shell, ACCENTS, THEMES};
use crate::mapping::{self, BlurStyle, Look, TintSource};
use crate::rules::{self, HotkeyAction};
use blurman_ui::app_window as ui;
use blurman_ui::components::BtnKind;
use blurman_ui::{drive, BackdropMode, Palette};
use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, AnyElement, Context, CursorStyle, FontWeight, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled,
};

impl Shell {
    pub(super) fn presets_page(&self, on: &On, p: &Palette) -> AnyElement {
        let mut cards = Cards::new(
            "Presets",
            "Saved looks you can put on any app. Save one with Save as preset on an app's glass.",
            p,
        );
        if self.settings.presets.is_empty() {
            cards.add(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(widgets::empty_note(
                        '\u{E734}',
                        "No presets",
                        "Open an app on the Apps page and use Save as preset.",
                        p,
                    ))
                    .child(div().pb(px(28.0)).child(ui::button(
                        "restore-presets",
                        "Add the built-in presets back",
                        BtnKind::Secondary,
                        true,
                        p,
                        on.click(Message::RestorePresets),
                    )))
                    .into_any_element(),
            );
            return widgets::page("presets", cards.done());
        }
        // "Use on" puts a preset on the app picked on the Apps page.
        let target = self
            .selected
            .clone()
            .filter(|process| self.store.rule(process).is_some());
        let column = (self.content_width - 2.0 * widgets::PAGE_PAD).min(widgets::PAGE_WIDTH);
        let cols: u16 = if column >= 700.0 { 3 } else if column >= 440.0 { 2 } else { 1 };
        const GAP: f32 = 12.0;
        let thumb_w = ((column - GAP * (cols as f32 - 1.0)) / cols as f32 - 18.0).floor();
        let thumb_h = (thumb_w * 0.56).floor();
        let target_name = target.as_ref().map(|process| self.display_name(process));
        let hover = p.hover_bg;
        let tiles = self.settings.presets.iter().enumerate().map(|(index, preset)| {
            drive::text(&preset.name);
            let summary = preset_summary(&preset.look);
            drive::text(&summary);
            let in_use = self.store.rules.iter().filter(|rule| rule.look == preset.look).count();
            let icon = |id: String, code: char, name: String, message: Message| {
                let press = drive::pressable(&name, true, on.click(message));
                div()
                    .id(gpui::SharedString::from(id))
                    .size(px(30.0))
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.subtext)
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover))
                    .on_click(move |e, w, cx| press(e, w, cx))
                    .child(widgets::glyph(code, 13.0))
            };
            div()
                .min_w_0()
                .rounded(px(12.0))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.border)
                .flex()
                .flex_col()
                .child(div().p(px(8.0)).pb(px(0.0)).child(super::preview::preview(&preset.look, self.dark(), thumb_w, thumb_h, p)))
                .child(
                    div()
                        .px(px(14.0))
                        .pt(px(12.0))
                        .pb(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(px(14.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.text)
                                                        .child(preset.name.clone()),
                                                )
                                                .when(in_use > 0, |d| {
                                                    d.child(widgets::tag(
                                                        &if in_use == 1 { "1 app".to_string() } else { format!("{in_use} apps") },
                                                        p,
                                                    ))
                                                }),
                                        )
                                        .child(div().text_size(px(12.0)).line_height(px(17.0)).text_color(p.subtext).child(summary)),
                                )
                                .child(icon(format!("rename-{index}"), '\u{E70F}', format!("Rename {}", preset.name), Message::AskName(Naming::Rename(index))))
                                .child(icon(format!("delete-{index}"), '\u{E74D}', format!("Delete {}", preset.name), Message::DeletePreset(index))),
                        )
                        .when_some(target_name.clone(), |d, name| {
                            d.child(ui::button_named(
                                &format!("use-{index}"),
                                &format!("Use on {name}"),
                                &format!("Use {} on the picked app", preset.name),
                                BtnKind::Secondary,
                                true,
                                p,
                                on.click(Message::ApplyPreset(index)),
                            ))
                        }),
                )
                .into_any_element()
        });
        cards.between(widgets::label(&format!("Your presets · {}", self.settings.presets.len()), p));
        cards.between(div().grid().grid_cols(cols).gap(px(GAP)).children(tiles).into_any_element());
        // Built-in presets that were deleted, or that a newer Blurman added since this list was
        // first made.
        let missing = self.settings.missing_presets();
        if !missing.is_empty() {
            let names = missing
                .iter()
                .map(|preset| preset.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            cards.heading("Built-in presets");
            cards.row(
                "Add the built-in presets back",
                &format!("Not in your list: {names}. Your own presets stay as they are."),
                Some(ui::button_named(
                    "restore-presets",
                    "Add them",
                    "Add the built-in presets back",
                    BtnKind::Secondary,
                    true,
                    p,
                    on.click(Message::RestorePresets),
                )),
            );
        }
        widgets::page("presets", cards.done())
    }

    pub(super) fn shortcuts_page(&self, on: &On, p: &Palette) -> AnyElement {
        let hotkeys = &self.settings.hotkeys;
        let problems = self.shared.hotkey_problems.get();
        let mut cards = Cards::new("Shortcuts", "Click a shortcut, then press the new keys.", p);
        cards.heading("Shortcuts");
        cards.row(
            "Use shortcuts",
            "Keys that work from any app, even while Blurman is in the tray.",
            Some(ui::switch(
                "use-shortcuts",
                "Use shortcuts",
                hotkeys.enabled,
                true,
                p,
                on.bool(Message::UseShortcuts),
            )),
        );
        for action in HotkeyAction::ALL {
            let current = hotkeys.get(action).to_string();
            let recording = self.recording == Some(action);
            let mut controls = Vec::new();
            if !current.is_empty() {
                controls.push(ui::button_named(
                    &format!("clear-{}", action.label()),
                    "Clear",
                    &format!("Turn off the shortcut for {}", action.label()),
                    BtnKind::Ghost,
                    hotkeys.enabled,
                    p,
                    on.click(Message::ClearShortcut(action)),
                ));
            }
            let shown = if recording {
                "Press keys…".to_string()
            } else if current.is_empty() {
                "Not set".to_string()
            } else {
                current.clone()
            };
            controls.push(
                div()
                    .min_w(px(140.0))
                    .flex()
                    .justify_end()
                    .child(ui::button_named(
                        &format!("record-{}", action.label()),
                        &shown,
                        &format!("Shortcut for {}", action.label()),
                        if recording { BtnKind::Primary } else { BtnKind::Secondary },
                        hotkeys.enabled,
                        p,
                        on.click(Message::Record(action)),
                    ))
                    .into_any_element(),
            );
            let problem = problems
                .iter()
                .find(|(known, _)| *known == action)
                .map(|(_, problem)| problem.clone())
                .filter(|_| hotkeys.enabled);
            let right = Some(widgets::hstack(controls));
            match (&problem, recording) {
                (_, true) => cards.row_with(
                    action.label(),
                    action_detail(action),
                    ui::caption("Press the new keys. Esc keeps the old ones; Backspace turns it off.", p),
                    right,
                ),
                (Some(problem), false) => cards.row_with(
                    action.label(),
                    action_detail(action),
                    widgets::warning(problem, p),
                    right,
                ),
                (None, false) => cards.row(action.label(), action_detail(action), right),
            }
        }
        cards.between(ui::caption(
            "A shortcut needs Ctrl, Alt or Win, so it never gets in the way of typing. F-keys work alone.",
            p,
        ));
        widgets::page("shortcuts", cards.done())
    }

    pub(super) fn auto_pause_page(&self, on: &On, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let auto = &self.settings.auto_pause;
        let mut cards = Cards::new(
            "Auto-pause",
            "While one of these is true, every app is back to normal. Your rules stay as they are, and apps frost again when it ends.",
            p,
        );
        cards.between(match self.shared.auto_paused.get() {
            Some(reason) => widgets::notice(
                "Auto-paused",
                &format!("{reason}. Every app is back to normal until that ends."),
                Tone::Warning,
                p,
            ),
            None => widgets::notice("", "Not auto-paused right now.", Tone::Info, p),
        });
        cards.heading("Pause on its own");
        cards.row(
            "While battery saver is on",
            "Saves the little power the glass uses.",
            Some(ui::switch(
                "battery-saver",
                "While battery saver is on",
                auto.battery_saver,
                true,
                p,
                on.bool(Message::BatterySaver),
            )),
        );
        cards.row(
            "During Do not disturb or presentation mode",
            "Includes the Do not disturb Windows turns on for games and full-screen video.",
            Some(ui::switch(
                "quiet",
                "During Do not disturb or presentation mode",
                auto.quiet,
                true,
                p,
                on.bool(Message::Quiet),
            )),
        );
        let times = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(widgets::field(&self.inputs.from, "From", 90.0, p, cx))
            .child(div().text_size(px(13.0)).text_color(p.text).child("and"))
            .child(widgets::field(&self.inputs.until, "Until", 90.0, p, cx));
        // A time still being typed is not saved yet: say what a whole one looks like.
        let under = if self.typing_time {
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(times)
                .child(widgets::warning(
                    "Type a time like 22:00. Until then the last one is kept.",
                    p,
                ))
                .into_any_element()
        } else {
            times.into_any_element()
        };
        cards.row_with(
            "Every day between",
            "Times are 24-hour. A span past midnight, like 22:00 to 07:00, works.",
            under,
            Some(ui::switch(
                "schedule",
                "Every day between these times",
                auto.schedule,
                true,
                p,
                on.bool(Message::Schedule),
            )),
        );
        widgets::page("auto-pause", cards.done())
    }

    pub(super) fn settings_page(&self, on: &On, p: &Palette) -> AnyElement {
        let appearance = &self.settings.appearance;
        let theme = THEMES
            .iter()
            .position(|(key, _)| *key == appearance.theme)
            .unwrap_or(0);
        let accent = ACCENTS
            .iter()
            .position(|(key, _)| key.eq_ignore_ascii_case(&appearance.accent))
            .unwrap_or(0);
        let backdrop = match super::backdrop(appearance) {
            BackdropMode::FrostedGlass => 0,
            BackdropMode::Subtle => 1,
            BackdropMode::Solid => 2,
        };
        let names = |list: &[(&'static str, &'static str); 3]| -> [&'static str; 3] {
            [list[0].1, list[1].1, list[2].1]
        };
        let mut cards = Cards::new(
            "Settings",
            "For Blurman itself. Each app's glass is set on the Apps page.",
            p,
        );
        cards.heading("Appearance");
        cards.row(
            "Theme",
            "Light, dark, or whatever Windows is set to",
            Some(ui::choices("theme", "Theme", &names(&THEMES), theme, true, p, on.index(Message::Theme))),
        );
        cards.row(
            "Accent",
            "The color of buttons, switches and the page you are on",
            Some(ui::choices("accent", "Accent", &names(&ACCENTS), accent, true, p, on.index(Message::Accent))),
        );
        cards.row(
            "Backdrop",
            "What shows behind this window: frosted glass, a faint tint of the desktop, or a solid color",
            Some(ui::choices(
                "backdrop",
                "Backdrop",
                &names(&super::window::BACKDROPS),
                backdrop,
                true,
                p,
                on.index(Message::Backdrop),
            )),
        );
        cards.row(
            "Compact sidebar",
            "Only the pages' icons",
            Some(ui::switch(
                "compact",
                "Compact sidebar",
                appearance.compact_sidebar,
                true,
                p,
                on.bool(Message::Compact),
            )),
        );
        cards.heading("Startup and tray");
        cards.row(
            "Start with Windows",
            "Starts quietly in the tray when you sign in, so your apps are frosted from the start.",
            Some(ui::switch("startup", "Start with Windows", self.startup, true, p, on.bool(Message::Startup))),
        );
        cards.row(
            "Keep in tray when the window closes",
            "Apps stay frosted. Click the tray icon to come back, or right-click it to pause, switch apps, or exit.",
            Some(ui::switch(
                "tray",
                "Keep in tray when the window closes",
                self.settings.close_to_tray,
                true,
                p,
                on.bool(Message::Tray),
            )),
        );
        // BLURMAN_UI_STORE (debug builds, for the Store's pictures) shows it as the Store has it.
        let store_version = crate::package::is_packaged()
            || (cfg!(debug_assertions) && std::env::var_os("BLURMAN_UI_STORE").is_some());
        cards.heading("Updates");
        if store_version {
            cards.row(
                "Updates come from the Microsoft Store",
                "The Store installs new versions of Blurman on its own.",
                None,
            );
        } else {
            // A copy built from the source: new versions come from the Store, or from building
            // it again.
            cards.row(
                "Get Blurman from the Microsoft Store",
                "Signed by Microsoft, and it updates itself.",
                Some(ui::button("open-store", "Open the Store", BtnKind::Secondary, true, p, on.click(Message::OpenStore))),
            );
        }
        cards.heading("Rules and presets");
        cards.row(
            "Where they are kept",
            &rules::app_dir_on_disk().display().to_string(),
            Some(widgets::glyph_button(
                "open-folder",
                '\u{E838}',
                "Open folder",
                BtnKind::Secondary,
                true,
                p,
                on.click(Message::OpenFolder),
            )),
        );
        cards.row(
            "Back up",
            "Save every rule and preset to a file, to keep or to move to another PC.",
            Some(widgets::glyph_button(
                "export",
                '\u{E74E}',
                "Back up…",
                BtnKind::Secondary,
                true,
                p,
                on.click(Message::Export),
            )),
        );
        cards.row(
            "Restore",
            "Add the rules and presets from a back-up. One with the same name is replaced.",
            Some(widgets::glyph_button(
                "import",
                '\u{E8B5}',
                "Restore…",
                BtnKind::Secondary,
                true,
                p,
                on.click(Message::Import),
            )),
        );
        cards.row(
            "Delete every rule",
            "Every app goes back to normal. Presets and settings stay. Blurman asks first.",
            Some(ui::button(
                "delete-all",
                "Delete all rules…",
                BtnKind::Danger,
                !self.store.rules.is_empty(),
                p,
                on.click(Message::AskDeleteAll),
            )),
        );
        let about = format!(
            "Blurman {} · Each frosted app is faded, and a blurred glass window sits right behind it. MIT license ·",
            env!("CARGO_PKG_VERSION")
        );
        let press = drive::pressable("Source on GitHub", true, on.click(Message::OpenSource));
        cards.between(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .child(ui::caption(&about, p))
                .child(
                    div()
                        .id("source")
                        .text_size(px(12.0))
                        .text_color(p.accent)
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.underline())
                        .on_click(move |e, w, cx| press(e, w, cx))
                        .child("Source on GitHub"),
                )
                .into_any_element(),
        );
        widgets::page("settings", cards.done())
    }
}

fn action_detail(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::Pause => "Every app goes back to normal, or frosts again.",
        HotkeyAction::FrostFront => "Frosts the app you are using, or switches its rule off.",
        HotkeyAction::Peek => "Every frosted app shows solid while you hold the keys.",
        HotkeyAction::MoreGlass => "Makes the app you are using 5% more see-through.",
        HotkeyAction::LessGlass => "Makes the app you are using 5% less see-through.",
    }
}

/// A preset in a few words: its glass, how see-through, and what its finish changes.
fn preset_summary(look: &Look) -> String {
    let mut parts = vec![
        match look.style {
            BlurStyle::Frost => "Frost".to_string(),
            BlurStyle::Acrylic => "Acrylic".to_string(),
        },
        format!("{}% see-through", look.transparency),
        match look.style {
            BlurStyle::Frost => format!("blur {}", look.blur),
            BlurStyle::Acrylic => format!("milkiness {}", look.blur),
        },
    ];
    let finish = &look.finish;
    if finish.tint_source != TintSource::Custom {
        parts.push(match finish.tint_source {
            TintSource::Theme => "theme tint".to_string(),
            _ => "accent tint".to_string(),
        });
    } else if finish.tint_amount > 0 {
        parts.push(format!("tint {}%", finish.tint_amount));
    }
    if finish.saturation != mapping::SATURATION_DEFAULT {
        parts.push(format!("saturation {}%", finish.saturation));
    }
    if finish.milk > 0 {
        parts.push(format!("milk {}", finish.milk));
    }
    if finish.contrast > 0 {
        parts.push(format!("contrast {}", finish.contrast));
    }
    if finish.grain > 0 {
        parts.push(format!("grain {}", finish.grain));
    }
    parts.join(", ")
}

