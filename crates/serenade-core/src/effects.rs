use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const BANDS: [u16; 10] = [31, 62, 125, 250, 500, 1_000, 2_000, 4_000, 8_000, 16_000];

const MOST_TENTHS: i16 = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "f32", into = "f32")]
pub struct Decibels {
    tenths: i16,
}

impl Decibels {
    pub const MOST: Self = Self::tenths(MOST_TENTHS);
    pub const LEAST: Self = Self::tenths(-MOST_TENTHS);

    const fn tenths(tenths: i16) -> Self {
        Self { tenths }
    }

    const fn whole(decibels: i8) -> Self {
        Self::tenths(decibels as i16 * 10)
    }

    pub fn get(self) -> f32 {
        f32::from(self.tenths) / 10.0
    }

    pub fn is_zero(self) -> bool {
        self.tenths == 0
    }
}

impl From<f32> for Decibels {
    fn from(decibels: f32) -> Self {
        let tenths = (decibels * 10.0).round() as i16;
        Self::tenths(tenths.clamp(-MOST_TENTHS, MOST_TENTHS))
    }
}

impl From<Decibels> for f32 {
    fn from(decibels: Decibels) -> Self {
        decibels.get()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curve {
    pub preamp: Decibels,
    pub bands: [Decibels; BANDS.len()],
}

impl Curve {
    const fn whole(preamp: i8, bands: [i8; BANDS.len()]) -> Self {
        let mut curve = Self {
            preamp: Decibels::whole(preamp),
            bands: [Decibels::whole(0); BANDS.len()],
        };
        let mut at = 0;
        while at < bands.len() {
            curve.bands[at] = Decibels::whole(bands[at]);
            at += 1;
        }
        curve
    }

    pub fn is_flat(&self) -> bool {
        self.preamp.is_zero() && self.bands.iter().all(|band| band.is_zero())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Flat,
    MoreBass,
    LessBass,
    MoreTreble,
    LessTreble,
    Voices,
    Acoustic,
    Classical,
    Electronic,
    HipHop,
    Jazz,
    Pop,
    Rock,
    SmallSpeakers,
    LateNight,
}

impl Preset {
    pub const ALL: [Self; 15] = [
        Self::Flat,
        Self::MoreBass,
        Self::LessBass,
        Self::MoreTreble,
        Self::LessTreble,
        Self::Voices,
        Self::Acoustic,
        Self::Classical,
        Self::Electronic,
        Self::HipHop,
        Self::Jazz,
        Self::Pop,
        Self::Rock,
        Self::SmallSpeakers,
        Self::LateNight,
    ];

    pub const fn curve(self) -> Curve {
        match self {
            Self::Flat => Curve::whole(0, [0; BANDS.len()]),
            Self::MoreBass => Curve::whole(-6, [6, 6, 5, 3, 1, 0, 0, 0, 0, 0]),
            Self::LessBass => Curve::whole(0, [-8, -7, -5, -3, -1, 0, 0, 0, 0, 0]),
            Self::MoreTreble => Curve::whole(-6, [0, 0, 0, 0, 0, 1, 2, 4, 5, 6]),
            Self::LessTreble => Curve::whole(0, [0, 0, 0, 0, 0, -1, -2, -4, -6, -8]),
            Self::Voices => Curve::whole(-4, [-4, -3, -2, 0, 2, 4, 4, 3, 1, 0]),
            Self::Acoustic => Curve::whole(-4, [3, 3, 2, 1, 1, 1, 2, 3, 3, 2]),
            Self::Classical => Curve::whole(-4, [3, 2, 1, 0, 0, 0, 0, 1, 2, 3]),
            Self::Electronic => Curve::whole(-5, [5, 4, 2, 0, -1, 0, 1, 2, 4, 5]),
            Self::HipHop => Curve::whole(-5, [5, 5, 3, 1, -1, -1, 1, 1, 2, 3]),
            Self::Jazz => Curve::whole(-3, [3, 2, 1, 2, -1, -1, 0, 1, 2, 3]),
            Self::Pop => Curve::whole(-4, [-1, 0, 1, 2, 4, 4, 2, 1, 0, -1]),
            Self::Rock => Curve::whole(-5, [5, 4, 2, 1, -1, -1, 1, 3, 4, 4]),
            Self::SmallSpeakers => Curve::whole(-5, [-6, 0, 5, 4, 2, 0, 0, 1, 2, 2]),
            Self::LateNight => Curve::whole(-2, [-10, -7, -4, -1, 1, 2, 2, 1, -1, -3]),
        }
    }

    pub fn of(curve: &Curve) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.curve() == *curve)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnPreset {
    pub name: String,
    pub curve: Curve,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equalizer {
    pub is_on: bool,
    pub curve: Curve,
    pub own: Vec<OwnPreset>,
}

impl Equalizer {
    pub fn curve_in_force(&self) -> Curve {
        if self.is_on {
            self.curve
        } else {
            Curve::default()
        }
    }

    pub fn own_preset(&self) -> Option<&OwnPreset> {
        self.own.iter().find(|preset| preset.curve == self.curve)
    }

    pub fn keep_as(&mut self, name: &str) {
        let curve = self.curve;
        match self.own.iter_mut().find(|preset| preset.name == name) {
            Some(preset) => preset.curve = curve,
            None => self.own.push(OwnPreset {
                name: name.to_owned(),
                curve,
            }),
        }
    }

    pub fn forget(&mut self, name: &str) {
        self.own.retain(|preset| preset.name != name);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Speed {
    percent: u16,
}

impl Speed {
    pub const SLOWEST: Self = Self { percent: 50 };
    pub const NORMAL: Self = Self { percent: 100 };
    pub const FASTEST: Self = Self { percent: 200 };

    pub fn from_percent(percent: u16) -> Self {
        let percent = percent.clamp(Self::SLOWEST.percent, Self::FASTEST.percent);
        Self { percent }
    }

    pub fn percent(self) -> u16 {
        self.percent
    }

    pub fn factor(self) -> f64 {
        f64::from(self.percent) / 100.0
    }
}

impl Default for Speed {
    fn default() -> Self {
        Self::NORMAL
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pitch {
    semitones: i8,
}

impl Pitch {
    pub const LOWEST: Self = Self { semitones: -12 };
    pub const NORMAL: Self = Self { semitones: 0 };
    pub const HIGHEST: Self = Self { semitones: 12 };

    pub fn from_semitones(semitones: i8) -> Self {
        let semitones = semitones.clamp(Self::LOWEST.semitones, Self::HIGHEST.semitones);
        Self { semitones }
    }

    pub fn semitones(self) -> i8 {
        self.semitones
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tune {
    pub speed: Speed,
    pub pitch: Pitch,
}

impl Tune {
    pub fn is_normal(self) -> bool {
        self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub struct Crossfade {
    seconds: u8,
}

impl Crossfade {
    pub const LONGEST: Self = Self { seconds: 12 };

    pub fn seconds(self) -> u8 {
        self.seconds
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.seconds))
    }
}

impl From<u8> for Crossfade {
    fn from(seconds: u8) -> Self {
        let seconds = seconds.min(Self::LONGEST.seconds);
        Self { seconds }
    }
}

impl From<Crossfade> for u8 {
    fn from(crossfade: Crossfade) -> Self {
        crossfade.seconds
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    pub crossfade: Crossfade,
    pub skips_silence: bool,
    pub curve: Curve,
    pub tune: Tune,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_stay_inside_their_limits() {
        assert_eq!(Decibels::from(99.0), Decibels::MOST);
        assert_eq!(Decibels::from(f32::NEG_INFINITY), Decibels::LEAST);
        assert_eq!(Decibels::from(f32::NAN), Decibels::default());
        assert_eq!(Speed::from_percent(10), Speed::SLOWEST);
        assert_eq!(Speed::from_percent(900), Speed::FASTEST);
        assert_eq!(Pitch::from_semitones(-100), Pitch::LOWEST);
        assert_eq!(Crossfade::from(200), Crossfade::LONGEST);
    }

    #[test]
    fn a_curve_reads_like_a_person_would_write_it() {
        let curve = Curve {
            preamp: Decibels::from(-1.5),
            ..Preset::MoreBass.curve()
        };
        let text = serde_json::to_string(&curve).unwrap();
        assert!(text.starts_with(r#"{"preamp":-1.5,"bands":[6.0,6.0,5.0"#));
        assert_eq!(serde_json::from_str::<Curve>(&text).unwrap(), curve);
    }

    #[test]
    fn presets_are_told_apart_by_their_curve() {
        for preset in Preset::ALL {
            assert_eq!(Preset::of(&preset.curve()), Some(preset));
        }
        let mut equalizer = Equalizer {
            curve: Curve::whole(0, [1; 10]),
            ..Equalizer::default()
        };
        assert_eq!(Preset::of(&equalizer.curve), None);
        equalizer.keep_as("Kitchen");
        equalizer.curve = Curve::whole(0, [2; 10]);
        equalizer.keep_as("Kitchen");
        assert_eq!(equalizer.own.len(), 1);
        assert!(
            equalizer
                .own_preset()
                .is_some_and(|own| own.name == "Kitchen")
        );
        equalizer.forget("Kitchen");
        assert_eq!(equalizer.own_preset(), None);
    }

    #[test]
    fn a_switched_off_equalizer_changes_nothing() {
        let mut equalizer = Equalizer {
            curve: Preset::Rock.curve(),
            ..Equalizer::default()
        };
        assert!(equalizer.curve_in_force().is_flat());
        equalizer.is_on = true;
        assert_eq!(equalizer.curve_in_force(), Preset::Rock.curve());
    }
}
