use serde::{Deserialize, Serialize};

const LOUDEST: u8 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "u8")]
pub struct Volume(u8);

impl Volume {
    pub fn percent(self) -> u8 {
        self.0
    }

    pub fn typed(text: &str) -> Option<Self> {
        let number = text.trim().trim_end_matches('%').trim_end();
        let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| Self::from(number.parse::<u8>().unwrap_or(LOUDEST)))
    }

    pub fn step(self, steps: i32) -> Self {
        let wanted = i32::from(self.0).saturating_add(steps);
        Self(wanted.clamp(0, i32::from(LOUDEST)) as u8)
    }

    pub fn softened(self, loudness: f32) -> Self {
        Self((f32::from(self.0) * loudness.clamp(0.0, 1.0)).round() as u8)
    }

    pub fn gain(self) -> f32 {
        let part = f32::from(self.0) / f32::from(LOUDEST);
        part * part
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self(LOUDEST)
    }
}

impl From<u8> for Volume {
    fn from(percent: u8) -> Self {
        Self(percent.min(LOUDEST))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_are_limited_and_text_is_ignored() {
        let typed = |text| Volume::typed(text).map(Volume::percent);
        assert_eq!(typed("35"), Some(35));
        assert_eq!(typed(" 7 % "), Some(7));
        assert_eq!(typed("250"), Some(100));
        assert_eq!(typed("99999999999999999999"), Some(100));
        for text in ["", "%", "loud", "-5", "3.5", "½"] {
            assert_eq!(typed(text), None, "{text}");
        }
    }

    #[test]
    fn the_wheel_stops_at_both_ends() {
        let volume = Volume::from(98);
        assert_eq!(volume.step(1).percent(), 99);
        assert_eq!(volume.step(500).percent(), 100);
        assert_eq!(volume.step(i32::MIN).percent(), 0);
    }

    #[test]
    fn a_saved_value_is_limited() {
        let read = |text| serde_json::from_str::<Volume>(text).unwrap().percent();
        assert_eq!((read("40"), read("240")), (40, 100));
    }

    #[test]
    fn silence_and_full_volume_are_exact() {
        assert_eq!(Volume::from(0).gain(), 0.0);
        assert_eq!(Volume::from(100).gain(), 1.0);
    }
}
