use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::{
    bans::Bans,
    effects::{Crossfade, Effects, Equalizer, Tune},
    provider::{Quality, QualityChoice},
};

pub const LARGEST_CACHE_MB: u32 = 50 * 1024;
pub const WHOLE_WORLD: &str = "ZZ";
pub const LOCAL_PORT: u16 = 26_538;
pub const SMALLEST_PORT: u16 = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColourChoice {
    #[default]
    Serenade,
    Cover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    Album,
    Playlist,
    Artist,
    Podcast,
    Charts,
    Search,
    Library,
    Downloads,
}

/// An entry of the sidebar that can be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Explore,
    Library,
    Liked,
    Downloads,
    Videos,
    Playlists,
}

/// What happens to the music when the window is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhenClosed {
    Tray,
    Quit,
}

/// What a combination of keys can do while another program is in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shortcut {
    Toggle,
    Next,
    Previous,
    Louder,
    Quieter,
    Like,
    Mini,
    Show,
}

/// What the status on Discord tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordChoice {
    pub is_on: bool,
    pub shows_artist: bool,
    pub shows_cover: bool,
    pub shows_time: bool,
    pub shows_link: bool,
    pub shows_invitation: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub quality: QualityChoice,
    pub output_device: Option<String>,
    pub pause_on_unplug: bool,
    pub crossfade_seconds: Crossfade,
    pub skip_silence: bool,
    pub equalizer: Equalizer,
    pub similar_songs_at_end: bool,
    pub skip_disliked: bool,
    pub never_play: Bans,
    pub prefer_album_version: bool,
    pub skip_parts_without_music: bool,
    pub record_plays: bool,
    pub is_private: bool,
    pub song_cache_mb: u32,
    pub save_quality: Quality,
    pub save_on_metered: bool,
    pub fetch_fixes: bool,
    pub check_updates: bool,
    pub lrclib_lyrics: bool,
    pub theme: ThemeChoice,
    pub colours: ColourChoice,
    pub theme_file: Option<String>,
    pub tint_percent: u8,
    pub interface_size: InterfaceSize,
    pub compact_lists: BTreeSet<ListKind>,
    pub hidden_shelves: BTreeSet<String>,
    pub hidden_places: BTreeSet<Place>,
    pub chart_country: String,
    pub mini_on_top: bool,
    pub videos_in_own_window: bool,
    pub when_closed: Option<WhenClosed>,
    pub taskbar_progress: bool,
    pub shortcuts: BTreeMap<Shortcut, String>,
    pub discord: DiscordChoice,
    pub knows_about_discord: bool,
    pub local_connection: bool,
    pub local_port: u16,
    pub is_set_up: bool,
}

/// How large everything in the windows is drawn, always one of [`InterfaceSize::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub struct InterfaceSize {
    percent: u8,
}

impl InterfaceSize {
    pub const ALL: [Self; 7] = [
        Self { percent: 80 },
        Self { percent: 90 },
        Self { percent: 100 },
        Self { percent: 110 },
        Self { percent: 125 },
        Self { percent: 140 },
        Self { percent: 150 },
    ];

    pub fn percent(self) -> u8 {
        self.percent
    }

    pub fn larger(self) -> Self {
        let next = Self::ALL.into_iter().find(|size| *size > self);
        next.unwrap_or(self)
    }

    pub fn smaller(self) -> Self {
        let next = Self::ALL.into_iter().rfind(|size| *size < self);
        next.unwrap_or(self)
    }
}

impl Default for InterfaceSize {
    fn default() -> Self {
        Self { percent: 100 }
    }
}

impl From<u8> for InterfaceSize {
    fn from(percent: u8) -> Self {
        let distance = |size: &Self| size.percent.abs_diff(percent);
        Self::ALL
            .into_iter()
            .min_by_key(distance)
            .unwrap_or_default()
    }
}

impl From<InterfaceSize> for u8 {
    fn from(size: InterfaceSize) -> Self {
        size.percent
    }
}

impl DiscordChoice {
    pub fn shows_portrait(self) -> bool {
        self.is_on && self.shows_artist && self.shows_cover
    }
}

impl Default for DiscordChoice {
    fn default() -> Self {
        Self {
            is_on: false,
            shows_artist: true,
            shows_cover: true,
            shows_time: true,
            shows_link: true,
            shows_invitation: true,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: QualityChoice::Auto,
            output_device: None,
            pause_on_unplug: true,
            crossfade_seconds: Crossfade::default(),
            skip_silence: false,
            equalizer: Equalizer::default(),
            similar_songs_at_end: true,
            skip_disliked: true,
            never_play: Bans::default(),
            prefer_album_version: true,
            skip_parts_without_music: false,
            record_plays: true,
            is_private: false,
            song_cache_mb: 1024,
            save_quality: Quality::High,
            save_on_metered: false,
            fetch_fixes: true,
            check_updates: true,
            lrclib_lyrics: false,
            theme: ThemeChoice::default(),
            colours: ColourChoice::default(),
            theme_file: None,
            tint_percent: 100,
            interface_size: InterfaceSize::default(),
            compact_lists: BTreeSet::new(),
            hidden_shelves: BTreeSet::new(),
            hidden_places: BTreeSet::new(),
            chart_country: WHOLE_WORLD.to_owned(),
            mini_on_top: true,
            videos_in_own_window: false,
            when_closed: None,
            taskbar_progress: false,
            shortcuts: BTreeMap::new(),
            discord: DiscordChoice::default(),
            knows_about_discord: false,
            local_connection: false,
            local_port: LOCAL_PORT,
            is_set_up: false,
        }
    }
}

impl Settings {
    pub fn in_force(&self) -> Self {
        let mut settings = self.clone();
        settings.fetch_fixes &= self.is_set_up;
        settings.check_updates &= self.is_set_up;
        settings.lrclib_lyrics &= self.is_set_up;
        settings.skip_parts_without_music &= self.is_set_up;
        settings
    }

    pub fn effects(&self, tune: Tune) -> Effects {
        Effects {
            crossfade: self.crossfade_seconds,
            skips_silence: self.skip_silence,
            curve: self.equalizer.curve_in_force(),
            tune,
        }
    }

    /// The settings without anything that names music, devices or files of the listener.
    pub fn without_names(&self) -> Self {
        let hide = |name: &Option<String>| name.as_ref().map(|_| "***".to_owned());
        Self {
            output_device: hide(&self.output_device),
            theme_file: hide(&self.theme_file),
            never_play: Bans::default(),
            hidden_shelves: BTreeSet::new(),
            ..self.clone()
        }
    }

    /// The settings with the usual look.
    pub fn with_usual_look(&self) -> Self {
        let usual = Self::default();
        Self {
            theme: usual.theme,
            colours: usual.colours,
            theme_file: usual.theme_file,
            tint_percent: usual.tint_percent,
            interface_size: usual.interface_size,
            ..self.clone()
        }
    }

    pub fn may_record_plays(&self) -> bool {
        self.record_plays && !self.is_private
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsText {
    written: Map<String, Value>,
}

#[derive(Debug, thiserror::Error)]
#[error("the settings file is not readable: {0}")]
pub struct UnreadableSettings(#[from] serde_json::Error);

impl SettingsText {
    pub fn parse(text: &str) -> Result<Self, UnreadableSettings> {
        let text = text.trim_start_matches('\u{feff}');
        Ok(Self {
            written: serde_json::from_str(text)?,
        })
    }

    pub fn settings(&self) -> Settings {
        let mut settings: Settings = accept_valid_values(&self.written);
        settings.song_cache_mb = settings.song_cache_mb.min(LARGEST_CACHE_MB);
        settings.tint_percent = settings.tint_percent.min(100);
        settings.local_port = settings.local_port.max(SMALLEST_PORT);
        settings
    }

    pub fn update(&mut self, settings: &Settings) {
        if let Ok(Value::Object(values)) = serde_json::to_value(settings) {
            self.written.extend(values);
        }
    }

    pub fn to_text(&self) -> String {
        format!("{:#}\n", Value::Object(self.written.clone()))
    }
}

fn accept_valid_values<T: Default + Serialize + DeserializeOwned>(
    written: &Map<String, Value>,
) -> T {
    let Ok(Value::Object(mut accepted)) = serde_json::to_value(T::default()) else {
        return T::default();
    };
    for (name, value) in written {
        let Some(before) = accepted.insert(name.clone(), value.clone()) else {
            accepted.remove(name);
            continue;
        };
        if serde_json::from_value::<T>(Value::Object(accepted.clone())).is_err() {
            accepted.insert(name.clone(), before);
        }
    }
    serde_json::from_value(Value::Object(accepted)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn read(written: Value) -> Settings {
        SettingsText::parse(&written.to_string())
            .unwrap()
            .settings()
    }

    #[test]
    fn wrong_values_fall_back_one_by_one() {
        let settings = read(json!({
            "quality": "ultra",
            "pause_on_unplug": "yes",
            "similar_songs_at_end": false,
            "song_cache_mb": -4,
            "output_device": 7,
        }));
        let expected = Settings {
            similar_songs_at_end: false,
            ..Settings::default()
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn unknown_keys_are_kept_when_a_setting_changes() {
        let mut text = SettingsText::parse(r#"{"later": [1, 2], "quality": "low"}"#).unwrap();
        let mut settings = text.settings();
        assert_eq!(settings.quality, QualityChoice::Low);
        settings.quality = QualityChoice::Normal;
        text.update(&settings);
        let again = SettingsText::parse(&text.to_text()).unwrap();
        assert_eq!(again.settings(), settings);
        assert_eq!(again.written["later"], json!([1, 2]));
    }

    #[test]
    fn a_crash_report_can_hold_settings_without_names() {
        let planted = "planted";
        let settings = read(json!({
            "output_device": planted,
            "theme_file": planted,
            "hidden_shelves": [planted],
            "never_play": {"songs": [{"id": "gAjR4_CbPpQ", "title": planted, "artists": []}]},
            "crossfade_seconds": 4,
        }));
        assert_eq!(settings.output_device.as_deref(), Some(planted));
        let safe = settings.without_names();
        assert!(!serde_json::to_string(&safe).unwrap().contains(planted));
        assert_eq!(safe.crossfade_seconds, settings.crossfade_seconds);
    }

    #[test]
    fn sizes_have_a_largest_value() {
        let settings = read(json!({"song_cache_mb": 4_000_000_000_u32, "tint_percent": 250}));
        assert_eq!(settings.song_cache_mb, LARGEST_CACHE_MB);
        assert_eq!(settings.tint_percent, 100);
    }

    #[test]
    fn the_interface_has_a_few_sizes() {
        let size = |percent: u8| read(json!({ "interface_size": percent })).interface_size;
        assert_eq!(size(0).percent(), 80);
        assert_eq!(size(112).percent(), 110);
        assert_eq!(size(255).percent(), 150);
        assert_eq!(size(100).larger().percent(), 110);
        assert_eq!(size(100).smaller().percent(), 90);
        assert_eq!(size(150).larger(), size(150));
        assert_eq!(size(80).smaller(), size(80));
        let written = serde_json::to_value(size(125)).unwrap();
        assert_eq!(written, json!(125));
    }

    #[test]
    fn the_status_on_discord_keeps_its_parts() {
        let settings = read(json!({"discord": {"is_on": true, "shows_time": false}}));
        let expected = DiscordChoice {
            is_on: true,
            shows_time: false,
            ..DiscordChoice::default()
        };
        assert_eq!(settings.discord, expected);
        assert_eq!(read(json!({"discord": true})), Settings::default());
        assert_eq!(read(json!({"local_port": 80})).local_port, SMALLEST_PORT);
        assert_eq!(read(json!({"local_port": 99_999})).local_port, LOCAL_PORT);
    }

    #[test]
    fn shortcuts_and_the_close_button_are_kept_by_name() {
        let settings = read(json!({
            "when_closed": "tray",
            "shortcuts": {"toggle": "Ctrl+Alt+P", "show": "F9"},
        }));
        assert_eq!(settings.when_closed, Some(WhenClosed::Tray));
        assert_eq!(settings.shortcuts[&Shortcut::Toggle], "Ctrl+Alt+P");
        assert_eq!(settings.shortcuts[&Shortcut::Show], "F9");
        let broken = read(json!({"when_closed": "never", "shortcuts": {"toggle": 5}}));
        assert_eq!(broken, Settings::default());
    }

    #[test]
    fn nothing_optional_is_sent_before_the_first_start_is_done() {
        let mut settings = Settings {
            lrclib_lyrics: true,
            skip_parts_without_music: true,
            ..Settings::default()
        };
        let in_force = settings.in_force();
        assert!(!in_force.fetch_fixes && !in_force.lrclib_lyrics);
        assert!(!in_force.skip_parts_without_music);
        settings.is_set_up = true;
        assert_eq!(settings.in_force(), settings);
    }

    #[test]
    fn a_broken_file_is_an_error_and_a_byte_order_mark_is_not() {
        for text in ["", "{", "[]", "null"] {
            assert!(SettingsText::parse(text).is_err(), "{text}");
        }
        assert!(SettingsText::parse("\u{feff}{}").is_ok());
    }

    fn any_value() -> impl Strategy<Value = Value> {
        prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            ".*".prop_map(Value::from),
            prop::collection::vec(any::<i32>(), 0..3).prop_map(Value::from),
        ]
    }

    proptest! {
        #[test]
        fn a_wrong_value_never_changes_another_one(name in any::<prop::sample::Index>(), value in any_value()) {
            let Value::Object(defaults) = serde_json::to_value(Settings::default()).unwrap() else {
                unreachable!()
            };
            let name = defaults.keys().nth(name.index(defaults.len())).unwrap();
            let settings = read(json!({ name.as_str(): value }));
            let Value::Object(read) = serde_json::to_value(settings).unwrap() else {
                unreachable!()
            };
            for (other, default) in defaults.iter().filter(|(other, _)| *other != name) {
                prop_assert_eq!(&read[other], default);
            }
        }
    }
}
