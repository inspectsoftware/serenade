use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::provider::QualityChoice;

pub const LARGEST_CACHE_MB: u32 = 50 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub quality: QualityChoice,
    pub output_device: Option<String>,
    pub pause_on_unplug: bool,
    pub similar_songs_at_end: bool,
    pub song_cache_mb: u32,
    pub fetch_fixes: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: QualityChoice::Auto,
            output_device: None,
            pause_on_unplug: true,
            similar_songs_at_end: true,
            song_cache_mb: 1024,
            fetch_fixes: true,
        }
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
    fn the_cache_has_a_largest_size() {
        let settings = read(json!({"song_cache_mb": 4_000_000_000_u32}));
        assert_eq!(settings.song_cache_mb, LARGEST_CACHE_MB);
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
        fn a_wrong_value_never_changes_another_one(name in 0..6_usize, value in any_value()) {
            let Value::Object(defaults) = serde_json::to_value(Settings::default()).unwrap() else {
                unreachable!()
            };
            let name = defaults.keys().nth(name).unwrap();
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
