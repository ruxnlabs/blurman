//! Rules the user asked for, plus the original style of every window we touched.

use crate::mapping::{self, BlurStyle, Finish, FocusLook, Look, Rgb, SavedStyle};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rule {
    pub process: String,
    #[serde(flatten)]
    pub look: Look,
    pub enabled: bool,
    /// How the window looks while it has focus.
    #[serde(default, skip_serializing_if = "is_same_focus")]
    pub focus: FocusLook,
    /// When not empty, only windows whose title matches one of these are frosted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_titles: Vec<String>,
    /// Windows whose title matches one of these are left alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_titles: Vec<String>,
}

fn is_same_focus(focus: &FocusLook) -> bool {
    *focus == FocusLook::Same
}

impl Rule {
    /// Whether a window with this title should be frosted. Windows are judged as their title
    /// changes, so a browser tab that becomes a skipped title goes back to solid.
    pub fn wants_title(&self, title: &str) -> bool {
        let any =
            |patterns: &[String]| patterns.iter().any(|pattern| title_matches(pattern, title));
        (self.only_titles.is_empty() || any(&self.only_titles)) && !any(&self.skip_titles)
    }

    pub fn filters_titles(&self) -> bool {
        !self.only_titles.is_empty() || !self.skip_titles.is_empty()
    }
}

/// Case-insensitive. A pattern with `*` must match the whole title, where `*` stands for
/// anything. A pattern without one matches anywhere in the title.
pub fn title_matches(pattern: &str, title: &str) -> bool {
    let pattern = pattern.trim().to_lowercase();
    if pattern.is_empty() {
        return false;
    }
    let title = title.to_lowercase();
    if !pattern.contains('*') {
        return title.contains(&pattern);
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, rest) = parts.split_first().expect("split yields one part");
    let Some(mut remaining) = title.strip_prefix(first) else {
        return false;
    };
    let (last, middle) = rest.split_last().expect("pattern has a star");
    for part in middle {
        match remaining.find(part) {
            Some(at) => remaining = &remaining[at + part.len()..],
            None => return false,
        }
    }
    remaining.len() >= last.len() && remaining.ends_with(last)
}

/// Title patterns as the window shows them: separated by `|`.
pub fn join_titles(patterns: &[String]) -> String {
    patterns.join(" | ")
}

pub fn split_titles(text: &str) -> Vec<String> {
    text.split('|')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Store {
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

impl Store {
    pub fn normalize(&mut self) {
        for rule in &mut self.rules {
            rule.process = mapping::normalize_process(&rule.process);
            rule.look = rule.look.clamped();
        }
        self.rules.retain(|rule| !rule.process.is_empty());
    }

    pub fn rule_mut(&mut self, process: &str) -> Option<&mut Rule> {
        let want = mapping::normalize_process(process);
        self.rules
            .iter_mut()
            .find(|rule| rule.process.eq_ignore_ascii_case(&want))
    }

    /// Frost an app with `look`, or switch its rule off if it is on. Returns whether it is now
    /// frosted. Used by the shortcut and the tray, which act on whatever app you were using.
    pub fn toggle_app(&mut self, process: &str, look: Look) -> bool {
        let frosted = match self.rule_mut(process) {
            Some(rule) => {
                rule.enabled = !rule.enabled;
                rule.enabled
            }
            None => {
                self.upsert(new_rule(process, look));
                true
            }
        };
        if frosted {
            self.paused = false;
        }
        frosted
    }

    pub fn rule(&self, process: &str) -> Option<&Rule> {
        let want = mapping::normalize_process(process);
        self.rules
            .iter()
            .find(|rule| rule.process.eq_ignore_ascii_case(&want))
    }

    pub fn upsert(&mut self, mut rule: Rule) {
        rule.process = mapping::normalize_process(&rule.process);
        rule.look = rule.look.clamped();
        if let Some(existing) = self
            .rules
            .iter_mut()
            .find(|item| item.process.eq_ignore_ascii_case(&rule.process))
        {
            *existing = rule;
        } else if !rule.process.is_empty() {
            self.rules.push(rule);
        }
    }

    pub fn remove(&mut self, process: &str) -> bool {
        let want = mapping::normalize_process(process);
        let before = self.rules.len();
        self.rules
            .retain(|rule| !rule.process.eq_ignore_ascii_case(&want));
        before != self.rules.len()
    }

    pub fn clear(&mut self) {
        self.rules.clear();
        self.paused = false;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub process_start: u64,
    pub process: String,
    pub original_exstyle: i64,
    pub original_layered: bool,
    pub original_alpha: u8,
    /// The color key and flags of a window that was already layered. Missing in a state file
    /// written before these were kept, which means a plain alpha.
    #[serde(default)]
    pub original_color_key: u32,
    #[serde(default)]
    pub original_flags: Option<u32>,
}

impl PersistedWindow {
    pub fn new(
        hwnd: isize,
        pid: u32,
        process_start: u64,
        process: String,
        saved: &SavedStyle,
    ) -> Self {
        Self {
            hwnd,
            pid,
            process_start,
            process,
            original_exstyle: saved.exstyle,
            original_layered: saved.was_layered,
            original_alpha: saved.alpha,
            original_color_key: saved.color_key,
            original_flags: Some(saved.flags),
        }
    }

    pub fn saved_style(&self) -> SavedStyle {
        SavedStyle {
            exstyle: self.original_exstyle,
            was_layered: self.original_layered,
            alpha: self.original_alpha,
            color_key: self.original_color_key,
            flags: self.original_flags.unwrap_or(if self.original_layered {
                mapping::LAYERED_ALPHA
            } else {
                0
            }),
        }
    }
}

/// Window behavior. Start with Windows lives in the registry, not here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub close_to_tray: bool,
    pub hotkeys: Hotkeys,
    pub auto_pause: AutoPause,
    pub presets: Vec<Preset>,
    pub appearance: Appearance,
    pub depth: Depth,
}

/// Depth of field: the window you use stays sharp, and the ones behind it blur, more the further
/// back they are.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Depth {
    pub on: bool,
    /// Each layer's blur, as the Blur slider has it.
    pub blur: u8,
    /// How much each layer darkens, 0 to [`DEPTH_DIM_MAX`].
    pub dim: u8,
}

pub const DEPTH_DIM_MAX: u8 = 40;

impl Default for Depth {
    fn default() -> Self {
        Self {
            on: false,
            blur: 18,
            dim: 12,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            close_to_tray: false,
            hotkeys: Hotkeys::default(),
            auto_pause: AutoPause::default(),
            presets: default_presets(),
            appearance: Appearance::default(),
            depth: Depth::default(),
        }
    }
}

/// How Blurman's own window looks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Appearance {
    /// "blue", "mauve" or "lavender". Earlier windows saved "Windows" (the system accent) or the
    /// egui window's names; those read as blue.
    pub accent: String,
    /// "windows" to follow the Windows app mode, or "light" or "dark".
    pub theme: String,
    /// What shows behind the window: "frosted", "subtle" or "solid". Files from the WinUI and
    /// egui windows say "mica", "mica-alt", "acrylic" or "glass"; read it through
    /// [`Appearance::backdrop`].
    pub window: String,
    /// Show the sidebar as a rail of icons.
    pub compact_sidebar: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            accent: "blue".into(),
            theme: "windows".into(),
            window: "frosted".into(),
            compact_sidebar: false,
        }
    }
}

impl Appearance {
    /// The window's backdrop: "frosted", "subtle" or "solid". WinUI's Mica Alt was the subtle
    /// one; its Mica and Acrylic, and the egui window's glass, were frosted.
    pub fn backdrop(&self) -> &'static str {
        match self.window.as_str() {
            "subtle" | "mica-alt" => "subtle",
            "solid" => "solid",
            _ => "frosted",
        }
    }
}

/// What became of a new name typed for a preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renamed {
    Done,
    /// The name was empty or the one it already had.
    Kept,
    /// Another preset has that name.
    Taken,
}

impl Settings {
    /// Give the preset called `old` the name `new`.
    pub fn rename_preset(&mut self, old: &str, new: &str) -> Renamed {
        let new = new.trim();
        if new.is_empty() || new == old {
            return Renamed::Kept;
        }
        let taken = self
            .presets
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(new) && preset.name != old);
        if taken {
            return Renamed::Taken;
        }
        match self.presets.iter_mut().find(|preset| preset.name == old) {
            Some(preset) => {
                preset.name = new.to_string();
                Renamed::Done
            }
            None => Renamed::Kept,
        }
    }
}

/// Global shortcuts, written like "Ctrl+Alt+B". An empty one is switched off.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Hotkeys {
    pub enabled: bool,
    pub pause: String,
    pub frost_front: String,
    pub peek: String,
    pub more_glass: String,
    pub less_glass: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            enabled: true,
            pause: "Ctrl+Alt+B".into(),
            frost_front: "Ctrl+Alt+F".into(),
            peek: "Ctrl+Alt+Z".into(),
            more_glass: "Ctrl+Alt+PageUp".into(),
            less_glass: "Ctrl+Alt+PageDown".into(),
        }
    }
}

/// What each shortcut does. The discriminant is the id given to RegisterHotKey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Pause = 1,
    FrostFront = 2,
    Peek = 3,
    MoreGlass = 4,
    LessGlass = 5,
}

impl HotkeyAction {
    pub const ALL: [HotkeyAction; 5] = [
        HotkeyAction::Pause,
        HotkeyAction::FrostFront,
        HotkeyAction::Peek,
        HotkeyAction::MoreGlass,
        HotkeyAction::LessGlass,
    ];

    pub fn from_id(id: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|action| *action as usize == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            HotkeyAction::Pause => "Pause or resume",
            HotkeyAction::FrostFront => "Frost the app in front",
            HotkeyAction::Peek => "Hold to see apps solid",
            HotkeyAction::MoreGlass => "More see-through",
            HotkeyAction::LessGlass => "Less see-through",
        }
    }
}

impl Hotkeys {
    pub fn get(&self, action: HotkeyAction) -> &str {
        match action {
            HotkeyAction::Pause => &self.pause,
            HotkeyAction::FrostFront => &self.frost_front,
            HotkeyAction::Peek => &self.peek,
            HotkeyAction::MoreGlass => &self.more_glass,
            HotkeyAction::LessGlass => &self.less_glass,
        }
    }

    pub fn set(&mut self, action: HotkeyAction, combo: String) {
        let slot = match action {
            HotkeyAction::Pause => &mut self.pause,
            HotkeyAction::FrostFront => &mut self.frost_front,
            HotkeyAction::Peek => &mut self.peek,
            HotkeyAction::MoreGlass => &mut self.more_glass,
            HotkeyAction::LessGlass => &mut self.less_glass,
        };
        *slot = combo;
    }
}

/// Put every app back on its own while one of these holds, without touching the saved rules.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AutoPause {
    pub battery_saver: bool,
    /// Do not disturb, or presentation mode.
    pub quiet: bool,
    pub schedule: bool,
    /// Local time, "HH:MM". A window that crosses midnight, like 22:00 to 07:00, is fine.
    pub from: String,
    pub until: String,
}

impl Default for AutoPause {
    fn default() -> Self {
        Self {
            battery_saver: false,
            quiet: false,
            schedule: false,
            from: "22:00".into(),
            until: "07:00".into(),
        }
    }
}

impl AutoPause {
    pub fn any(&self) -> bool {
        self.battery_saver || self.quiet || self.schedule
    }

    /// Whether `now`, in minutes after midnight, falls inside the schedule.
    pub fn in_schedule(&self, now: u16) -> bool {
        let (Some(from), Some(until)) = (parse_clock(&self.from), parse_clock(&self.until)) else {
            return false;
        };
        if from <= until {
            (from..until).contains(&now)
        } else {
            now >= from || now < until
        }
    }
}

/// "7:05" or "07:05" to minutes after midnight.
impl AutoPause {
    /// Put back, from `last`, a time that does not read as one, as when it is half typed.
    pub fn keep_times_that_read(&mut self, last: &AutoPause) {
        if parse_clock(&self.from).is_none() {
            self.from = last.from.clone();
        }
        if parse_clock(&self.until).is_none() {
            self.until = last.until.clone();
        }
    }
}

/// Whether `text` is a time typed to the end, like "9:30" or "22:00". "9:3" reads as a time
/// too, but it is usually "9:30" still being typed, so the window waits for both minute digits.
pub fn whole_clock(text: &str) -> bool {
    parse_clock(text).is_some()
        && text
            .trim()
            .split_once(':')
            .is_some_and(|(_, minutes)| minutes.trim().len() == 2)
}

pub fn parse_clock(text: &str) -> Option<u16> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let hours: u16 = hours.trim().parse().ok()?;
    let minutes: u16 = minutes.trim().parse().ok()?;
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// A named look you can put on any app with one click.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    #[serde(flatten)]
    pub look: Look,
}

pub fn default_presets() -> Vec<Preset> {
    let preset = |name: &str, transparency, blur, style, finish| Preset {
        name: name.into(),
        look: Look {
            transparency,
            blur,
            style,
            finish,
        },
    };
    vec![
        preset("Subtle", 20, 30, BlurStyle::Frost, Finish::default()),
        preset("Heavy glass", 55, 90, BlurStyle::Frost, Finish::default()),
        preset(
            "Vibrant",
            40,
            60,
            BlurStyle::Frost,
            Finish {
                saturation: 170,
                grain: 25,
                ..Finish::default()
            },
        ),
        preset(
            "Smoke",
            45,
            70,
            BlurStyle::Frost,
            Finish {
                tint: Rgb(0x10, 0x10, 0x14),
                tint_amount: 35,
                saturation: 80,
                grain: 15,
                ..Finish::default()
            },
        ),
        preset("Milky", 40, 60, BlurStyle::Acrylic, Finish::default()),
        // Dark parts of the backdrop turn a faded white app murky grey, so it looks see-through
        // instead of frosted. Milk lifts them to bright the way light acrylic does, keeping their
        // color, so the app can show a little more glass without going grey. Full milk leaves no
        // smudges at all, and the stronger colors make up for how pale milk makes them.
        preset(
            "Light apps",
            35,
            90,
            BlurStyle::Frost,
            Finish {
                milk: 100,
                saturation: 170,
                grain: 8,
                ..Finish::default()
            },
        ),
    ]
}

impl Settings {
    pub fn preset(&self, name: &str) -> Option<&Preset> {
        self.presets
            .iter()
            .find(|preset| preset.name.eq_ignore_ascii_case(name.trim()))
    }

    /// The built-in presets this list lacks: ones deleted, and ones a newer Blurman added.
    pub fn missing_presets(&self) -> Vec<Preset> {
        default_presets()
            .into_iter()
            .filter(|preset| self.preset(&preset.name).is_none())
            .collect()
    }

    /// Add a preset, or replace the one with the same name.
    pub fn save_preset(&mut self, preset: Preset) {
        match self
            .presets
            .iter_mut()
            .find(|item| item.name.eq_ignore_ascii_case(&preset.name))
        {
            Some(existing) => *existing = preset,
            None => self.presets.push(preset),
        }
    }
}

/// What `blurman export` writes and `blurman import` reads.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Bundle {
    pub rules: Vec<Rule>,
    pub presets: Vec<Preset>,
}

/// What `blurman import` reads: a bundle, and which of its two lists the file really has. Any
/// JSON object parses as an empty bundle, so a file with neither list is refused: it is some
/// other file, and `--replace` would delete everything for it.
#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    pub bundle: Bundle,
    pub has_rules: bool,
    pub has_presets: bool,
}

pub fn parse_import(text: &str) -> Result<Imported, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|err| err.to_string())?;
    let has = |key: &str| value.get(key).is_some_and(|list| list.is_array());
    let (has_rules, has_presets) = (has("rules"), has("presets"));
    if !has_rules && !has_presets {
        return Err("it has no rules or presets".into());
    }
    let bundle = serde_json::from_value(value).map_err(|err| err.to_string())?;
    Ok(Imported {
        bundle,
        has_rules,
        has_presets,
    })
}

pub fn load_settings() -> Settings {
    load_settings_from(&settings_path())
}

/// The settings file, only if it is there and reads cleanly. For picking up an outside change,
/// where the defaults must not stand in for a file that could not be read just now.
pub fn read_settings() -> Option<Settings> {
    read_settings_from(&settings_path())
}

/// A settings file that does not parse is kept aside like a rules file, so the next save does
/// not replace the user's presets and shortcuts with the defaults.
fn load_settings_from(path: &Path) -> Settings {
    read_settings_from(path).unwrap_or_default()
}

fn read_settings_from(path: &Path) -> Option<Settings> {
    settings_in(path).ok().flatten()
}

/// The settings to change and save again, as `blurman import` does. A missing file means the
/// defaults, but a file that is there and cannot be read is an error: saving the defaults over
/// it would lose the user's presets and shortcuts.
pub fn settings_to_edit() -> Result<Settings, String> {
    Ok(settings_in(&settings_path())?.unwrap_or_default())
}

/// None for a missing file, and for one that does not parse, which is set aside.
fn settings_in(path: &Path) -> Result<Option<Settings>, String> {
    let Some(text) = read_text(path)? else {
        return Ok(None);
    };
    match serde_json::from_str(&text) {
        Ok(settings) => Ok(Some(settings)),
        Err(err) => {
            set_aside(path, &err.to_string());
            Ok(None)
        }
    }
}

/// The text of a file, or None if there is no such file. Another Blurman may be replacing the
/// file at this moment, which can fail a read for an instant, so a failed read is tried again
/// before it counts.
fn read_text(path: &Path) -> Result<Option<String>, String> {
    let mut tries = 0;
    loop {
        match fs::read_to_string(path) {
            Ok(text) => return Ok(Some(text)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                tries += 1;
                if tries == READ_TRIES {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    return Err(format!("Could not read {name}: {err}"));
                }
                std::thread::sleep(RETRY_AFTER);
            }
        }
    }
}

const READ_TRIES: u32 = 4;
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_millis(15);

pub fn save_settings(settings: &Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(settings).map_err(|err| err.to_string())?;
    write_atomic(&settings_path(), &text)
}

pub fn settings_path() -> PathBuf {
    app_dir().join("settings.json")
}

/// Where the files really are, to show and open. The Microsoft Store version reads and writes
/// `app_dir`, but Windows keeps those files in the package's own folder.
pub fn app_dir_on_disk() -> PathBuf {
    match crate::package::family_name() {
        Some(family) => dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Packages")
            .join(family)
            .join("LocalCache")
            .join("Roaming")
            .join(crate::ipc::scoped("Blurman")),
        None => app_dir(),
    }
}

pub fn app_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join(crate::ipc::scoped("Blurman"))
}

pub fn rules_path() -> PathBuf {
    app_dir().join("rules.json")
}

pub fn state_path() -> PathBuf {
    app_dir().join("state.json")
}

/// Set when an unreadable rules file was moved aside, until someone reports it.
static RECOVERED: Mutex<Option<String>> = Mutex::new(None);

/// The rules, for showing. Anything that changes the rules and saves them again uses [`read`],
/// so a file that could not be read is never replaced by an empty one.
pub fn load() -> Store {
    read().unwrap_or_default()
}

/// The rules, or why the file could not be read. A missing file is no rules yet, and a file
/// that does not parse is set aside and also counts as no rules.
pub fn read() -> Result<Store, String> {
    read_from(&rules_path())
}

fn read_from(path: &Path) -> Result<Store, String> {
    let mut store = match read_text(path)? {
        Some(text) => match serde_json::from_str(&text) {
            Ok(store) => store,
            Err(err) => {
                set_aside(path, &err.to_string());
                Store::default()
            }
        },
        None => Store::default(),
    };
    store.normalize();
    Ok(store)
}

#[cfg(test)]
fn load_from(path: &Path) -> Store {
    read_from(path).unwrap_or_default()
}

/// Keep a rules or settings file that does not parse, so the next save does not overwrite what
/// the user had.
fn set_aside(path: &Path, reason: &str) {
    let backup = path.with_extension("json.bad");
    if fs::rename(path, &backup).is_err() {
        return;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let note = format!(
        "{name} could not be read ({reason}). It was kept as {}.",
        backup.display()
    );
    if let Ok(mut slot) = RECOVERED.lock() {
        *slot = Some(note);
    }
}

/// The message about a rules file moved aside, once.
pub fn take_recovery_note() -> Option<String> {
    RECOVERED.lock().ok().and_then(|mut slot| slot.take())
}

pub fn save(store: &Store) -> Result<(), String> {
    let text = serde_json::to_string_pretty(store).map_err(|err| err.to_string())?;
    write_atomic(&rules_path(), &text)
}

pub fn load_state() -> Vec<PersistedWindow> {
    match read_text(&state_path()) {
        Ok(Some(text)) => serde_json::from_str(&text).unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub fn save_state(windows: &[PersistedWindow]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(windows).map_err(|err| err.to_string())?;
    write_atomic(&state_path(), &text)
}

/// Readers never see a half-written file, so a reload mid-save cannot wipe the rules.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    // The window, the effect thread, and a command can all save at once. Each gets a temp file
    // of its own, so one never renames what another is still writing.
    static SAVES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let temp = path.with_extension(format!(
        "json.{}-{}.tmp",
        std::process::id(),
        SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::write(&temp, text).map_err(|err| err.to_string())?;
    // The rename fails for an instant while another Blurman has the file open to read it.
    let mut tries = 0;
    loop {
        match fs::rename(&temp, path) {
            Ok(()) => return Ok(()),
            Err(err) => {
                tries += 1;
                if tries == READ_TRIES {
                    let _ = fs::remove_file(&temp);
                    return Err(err.to_string());
                }
                std::thread::sleep(RETRY_AFTER);
            }
        }
    }
}

/// Remove temp files a save left behind when Blurman was ended in the middle of one, as Windows
/// does at shutdown. Only old ones: another Blurman may be saving right now.
pub fn clear_stale_temp_files() {
    let Ok(entries) = fs::read_dir(app_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry
            .metadata()
            .and_then(|data| data.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > std::time::Duration::from_secs(60));
        if old && path.extension().is_some_and(|ext| ext == "tmp") {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn new_rule(process: &str, look: Look) -> Rule {
    Rule {
        process: mapping::normalize_process(process),
        look: look.clamped(),
        enabled: true,
        focus: FocusLook::Same,
        only_titles: Vec::new(),
        skip_titles: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn look(transparency: u8, blur: u8, style: BlurStyle) -> Look {
        Look {
            transparency,
            blur,
            style,
            finish: Finish::default(),
        }
    }

    #[test]
    fn an_import_needs_rules_or_presets() {
        // settings.json, or any other JSON object, is not an export.
        assert!(parse_import(r#"{"close_to_tray":true}"#).is_err());
        assert!(parse_import("[]").is_err());
        let only_rules = parse_import(r#"{"rules":[]}"#).unwrap();
        assert!(only_rules.has_rules && !only_rules.has_presets);
        let both = parse_import(r#"{"rules":[],"presets":[]}"#).unwrap();
        assert!(both.has_rules && both.has_presets);
    }

    #[test]
    fn a_time_is_whole_once_both_minute_digits_are_typed() {
        assert!(whole_clock("22:00"));
        assert!(whole_clock(" 9:30 "));
        assert!(!whole_clock("9:3"));
        assert!(!whole_clock("22:"));
        assert!(!whole_clock("25:00"));
    }

    #[test]
    fn missing_presets_are_the_built_ins_not_in_the_list() {
        let mut settings = Settings::default();
        assert!(settings.missing_presets().is_empty());
        settings
            .presets
            .retain(|preset| preset.name != "Light apps");
        let missing = settings.missing_presets();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].name, "Light apps");
    }

    #[test]
    fn upsert_matches_names_case_insensitively() {
        let mut store = Store::default();
        store.upsert(new_rule("Chrome", look(30, 40, BlurStyle::Frost)));
        store.upsert(new_rule("chrome.exe", look(50, 60, BlurStyle::Acrylic)));
        assert_eq!(store.rules.len(), 1);
        assert_eq!(store.rules[0].look.transparency, 50);
        assert_eq!(store.rules[0].look.blur, 60);
        assert_eq!(store.rules[0].look.style, BlurStyle::Acrylic);
        assert!(store.remove("CHROME.EXE"));
        assert!(store.rules.is_empty());
    }

    #[test]
    fn toggling_an_app_adds_then_switches_off_then_on() {
        let mut store = Store {
            paused: true,
            ..Store::default()
        };
        assert!(store.toggle_app("notepad", look(30, 40, BlurStyle::Frost)));
        assert!(!store.paused);
        assert!(!store.toggle_app("notepad.exe", Look::default()));
        assert!(!store.rule("notepad").unwrap().enabled);
        assert!(store.toggle_app("NOTEPAD.EXE", Look::default()));
        assert_eq!(store.rules.len(), 1);
        assert_eq!(store.rule("notepad").unwrap().look.transparency, 30);
    }

    #[test]
    fn title_patterns_match_like_people_expect() {
        assert!(title_matches("youtube", "Cats - YouTube - Google Chrome"));
        assert!(!title_matches("youtube", "Inbox - Gmail"));
        assert!(title_matches(
            "*- youtube -*",
            "Cats - YouTube - Google Chrome"
        ));
        assert!(title_matches("inbox*", "Inbox - Gmail"));
        assert!(!title_matches("gmail*", "Inbox - Gmail"));
        assert!(title_matches("*gmail", "Inbox - Gmail"));
        assert!(title_matches("a*b*b", "abb"));
        assert!(!title_matches("a*b*b", "ab"));
        assert!(!title_matches("  ", "anything"));

        let mut rule = new_rule("chrome", Look::default());
        assert!(rule.wants_title("anything"));
        rule.skip_titles = split_titles("YouTube | Netflix");
        assert_eq!(rule.skip_titles, vec!["YouTube", "Netflix"]);
        assert!(!rule.wants_title("Cats - YouTube"));
        assert!(rule.wants_title("Inbox"));
        rule.only_titles = vec!["Visual Studio Code".into()];
        assert!(!rule.wants_title("Inbox"));
        assert!(rule.wants_title("main.rs - Visual Studio Code"));
    }

    #[test]
    fn schedules_can_cross_midnight() {
        let night = AutoPause {
            schedule: true,
            ..AutoPause::default()
        };
        assert!(night.in_schedule(parse_clock("23:30").unwrap()));
        assert!(night.in_schedule(parse_clock("6:59").unwrap()));
        assert!(!night.in_schedule(parse_clock("07:00").unwrap()));
        assert!(!night.in_schedule(parse_clock("12:00").unwrap()));
        let day = AutoPause {
            from: "09:00".into(),
            until: "17:30".into(),
            ..night
        };
        assert!(day.in_schedule(parse_clock("12:00").unwrap()));
        assert!(!day.in_schedule(parse_clock("17:30").unwrap()));
        assert_eq!(parse_clock("24:00"), None);
        assert_eq!(parse_clock("noon"), None);
    }

    #[test]
    fn old_settings_files_get_the_new_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"close_to_tray":true}"#).unwrap();
        assert!(settings.close_to_tray);
        // Files from when Blurman could check for updates still read.
        let older: Settings = serde_json::from_str(r#"{"check_updates":true}"#).unwrap();
        assert_eq!(older, Settings::default());
        assert!(settings.hotkeys.enabled);
        assert!(!settings.presets.is_empty());
        assert!(settings.preset("subtle").is_some());
        // A file from before the window could be restyled opens with the look as it ships.
        assert_eq!(settings.appearance, Appearance::default());
        assert_eq!(settings.appearance.backdrop(), "frosted");
        // The WinUI and egui windows' choices carry over.
        for (old, new) in [
            ("mica", "frosted"),
            ("mica-alt", "subtle"),
            ("acrylic", "frosted"),
            ("glass", "frosted"),
            ("solid", "solid"),
        ] {
            let file = format!(r#"{{"appearance":{{"window":"{old}"}}}}"#);
            let settings: Settings = serde_json::from_str(&file).unwrap();
            assert_eq!(settings.appearance.backdrop(), new);
        }
        let partly: Settings = serde_json::from_str(r#"{"appearance":{"accent":"Pink"}}"#).unwrap();
        assert_eq!(partly.appearance.accent, "Pink");
        assert_eq!(partly.appearance.theme, "windows");
        let roundtrip: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(roundtrip, settings);
    }

    #[test]
    fn rules_keep_their_finish_and_filters_through_a_save() {
        let mut rule = new_rule("code", look(30, 40, BlurStyle::Frost));
        rule.look.finish.tint = Rgb(1, 2, 3);
        rule.look.finish.tint_amount = 20;
        rule.focus = FocusLook::Solid;
        rule.skip_titles = vec!["Settings".into()];
        let text = serde_json::to_string(&rule).unwrap();
        assert!(text.contains("\"transparency\":30"), "{text}");
        assert!(text.contains("\"focus\":\"solid\""), "{text}");
        let back: Rule = serde_json::from_str(&text).unwrap();
        assert_eq!(back, rule);
        // A plain rule stays as small as it was before finishes existed.
        let plain = serde_json::to_string(&new_rule("notepad", Look::default())).unwrap();
        assert!(
            !plain.contains("finish") && !plain.contains("focus"),
            "{plain}"
        );
    }

    #[test]
    fn contrast_and_milk_roundtrip_and_older_finishes_get_none() {
        let older: Finish =
            serde_json::from_str(r##"{"tint":"#101014","tint_amount":35,"saturation":80}"##)
                .unwrap();
        assert_eq!((older.contrast, older.milk), (0, 0));
        assert_eq!(older.tint_amount, 35);
        let mut rule = new_rule("explorer", look(50, 60, BlurStyle::Frost));
        rule.look.finish.contrast = 40;
        rule.look.finish.milk = 85;
        let back: Rule = serde_json::from_str(&serde_json::to_string(&rule).unwrap()).unwrap();
        assert_eq!((back.look.finish.contrast, back.look.finish.milk), (40, 85));
        let wild = Finish {
            contrast: 250,
            milk: 250,
            ..Finish::default()
        };
        assert_eq!(wild.clamped().contrast, mapping::CONTRAST_MAX);
        assert_eq!(wild.clamped().milk, mapping::MILK_MAX);
    }

    #[test]
    fn the_light_apps_preset_is_milky_and_keeps_the_app_solid() {
        let preset = default_presets()
            .into_iter()
            .find(|preset| preset.name == "Light apps")
            .unwrap();
        let look = preset.look;
        assert_eq!(look.clamped(), look);
        assert_eq!(look.style, BlurStyle::Frost);
        // Much more see-through would fade the app's text too.
        assert!(look.transparency <= 40);
        // Milk, not a white wash or contrast, is what keeps a white app from turning grey.
        assert!(look.finish.milk >= 50);
        assert_eq!(look.finish.contrast, 0);
        assert_eq!(look.finish.tint_amount, 0);
    }

    #[test]
    fn stored_values_are_clamped() {
        let mut store: Store = serde_json::from_str(
            r#"{"rules":[{"process":"notepad","transparency":250,"blur":0,"enabled":true},
                         {"process":"  ","transparency":30,"blur":40,"enabled":true}]}"#,
        )
        .unwrap();
        store.normalize();
        assert_eq!(store.rules.len(), 1);
        assert_eq!(store.rules[0].process, "notepad.exe");
        assert_eq!(store.rules[0].look.transparency, mapping::TRANSPARENCY_MAX);
        assert_eq!(store.rules[0].look.blur, mapping::BLUR_MIN);
        assert_eq!(store.rules[0].look.style, BlurStyle::Frost);
        assert!(!store.paused);
    }

    #[test]
    fn an_unreadable_rules_or_settings_file_is_kept_aside_instead_of_lost() {
        let dir = std::env::temp_dir().join(format!("blurman-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rules.json");
        fs::write(&path, r#"{"rules":[{"process":"notepad.exe",}]}"#).unwrap();
        let store = load_from(&path);
        assert!(store.rules.is_empty());
        assert!(!path.exists());
        let kept = dir.join("rules.json.bad");
        assert!(fs::read_to_string(&kept).unwrap().contains("notepad.exe"));
        assert!(take_recovery_note().is_some_and(|note| note.contains("rules.json.bad")));
        assert!(take_recovery_note().is_none());

        // The same goes for settings: defaults for now, with the presets kept in the .bad file.
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"presets":[{"name":"Mine","transparency":30,}]}"#).unwrap();
        assert_eq!(load_settings_from(&path), Settings::default());
        assert!(!path.exists());
        let kept = dir.join("settings.json.bad");
        assert!(fs::read_to_string(&kept).unwrap().contains("Mine"));
        assert!(take_recovery_note().is_some_and(|note| note.starts_with("settings.json could")));
        // A missing file is a first run, not a problem, and not something to pick up either.
        assert_eq!(load_settings_from(&path), Settings::default());
        assert_eq!(read_settings_from(&path), None);
        assert_eq!(settings_in(&path), Ok(None));
        assert!(take_recovery_note().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_state_file_from_before_color_keys_still_restores() {
        let older = r#"[{"hwnd":1234,"pid":42,"process_start":7,"process":"notepad.exe",
            "original_exstyle":524288,"original_layered":true,"original_alpha":200}]"#;
        let windows: Vec<PersistedWindow> = serde_json::from_str(older).unwrap();
        let saved = windows[0].saved_style();
        assert!(saved.was_layered);
        assert_eq!((saved.alpha, saved.color_key), (200, 0));
        assert_eq!(saved.flags, mapping::LAYERED_ALPHA);
        // What is written now comes back as it was.
        let keyed = SavedStyle {
            exstyle: 524288,
            was_layered: true,
            alpha: 255,
            color_key: 0x00ff_00ff,
            flags: mapping::LAYERED_COLOR_KEY,
        };
        let window = PersistedWindow::new(1, 2, 3, "a.exe".into(), &keyed);
        let back: PersistedWindow =
            serde_json::from_str(&serde_json::to_string(&window).unwrap()).unwrap();
        assert_eq!(back.saved_style(), keyed);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error_and_not_an_empty_one() {
        let dir = std::env::temp_dir().join(format!("blurman-read-test-{}", std::process::id()));
        // A folder where the file should be: there, but not readable as a file.
        let rules = dir.join("rules.json");
        let settings = dir.join("settings.json");
        fs::create_dir_all(&rules).unwrap();
        fs::create_dir_all(&settings).unwrap();
        assert!(read_from(&rules).is_err_and(|err| err.contains("rules.json")));
        assert!(settings_in(&settings).is_err());
        // Nothing was moved aside or replaced.
        assert!(rules.is_dir() && settings.is_dir());
        assert_eq!(read_from(&dir.join("missing.json")), Ok(Store::default()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_at_the_same_moment_do_not_share_a_temp_file() {
        let dir = std::env::temp_dir().join(format!("blurman-save-test-{}", std::process::id()));
        let path = dir.join("rules.json");
        let writers: Vec<_> = (0..8)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let store = Store {
                        paused: n % 2 == 0,
                        rules: vec![new_rule("notepad", Look::default())],
                    };
                    let text = serde_json::to_string_pretty(&store).unwrap();
                    for _ in 0..25 {
                        // A rename can lose to another writer for good on a busy disk, but it
                        // must never leave a broken file behind.
                        let _ = write_atomic(&path, &text);
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let text = fs::read_to_string(&path).unwrap();
        let saved: Store = serde_json::from_str(&text).expect("a whole file");
        assert_eq!(saved.rules.len(), 1);
        let left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preset_takes_a_new_name_unless_it_is_empty_or_taken() {
        let mut settings = Settings::default();
        let first = settings.presets[0].name.clone();
        let second = settings.presets[1].name.clone();
        assert_eq!(settings.rename_preset(&first, "  "), Renamed::Kept);
        assert_eq!(settings.rename_preset(&first, &first), Renamed::Kept);
        assert_eq!(
            settings.rename_preset(&first, &second.to_uppercase()),
            Renamed::Taken
        );
        assert_eq!(settings.presets[0].name, first);
        assert_eq!(settings.rename_preset(&first, " Mine "), Renamed::Done);
        assert_eq!(settings.presets[0].name, "Mine");
        // Only the case changes: that is the same preset, not a clash.
        assert_eq!(settings.rename_preset("Mine", "MINE"), Renamed::Done);
        assert_eq!(settings.rename_preset("Gone", "Other"), Renamed::Kept);
    }

    #[test]
    fn a_half_typed_time_goes_back_to_the_last_one_that_read() {
        let saved = AutoPause::default();
        let mut typed = AutoPause {
            from: "2".into(),
            until: "06:30".into(),
            ..AutoPause::default()
        };
        typed.keep_times_that_read(&saved);
        assert_eq!(typed.from, saved.from);
        assert_eq!(typed.until, "06:30");
    }

    #[test]
    fn acrylic_style_roundtrips_and_old_rules_stay_frost() {
        let mut store: Store = serde_json::from_str(
            r#"{"rules":[
                {"process":"notepad.exe","transparency":30,"blur":40,"style":"acrylic","enabled":true},
                {"process":"chrome.exe","transparency":30,"blur":40,"enabled":true}
            ]}"#,
        )
        .unwrap();
        store.normalize();
        assert_eq!(store.rules[0].look.style, BlurStyle::Acrylic);
        assert_eq!(store.rules[1].look.style, BlurStyle::Frost);
        let text = serde_json::to_string(&store.rules[0]).unwrap();
        assert!(text.contains("\"style\":\"acrylic\""));
    }
}
