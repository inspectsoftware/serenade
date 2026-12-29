use std::{fs, path::Path};

use serde_json::{Map, Value};

use super::{
    colour::{Colour, Oklch},
    palette::{LEAST_CONTRAST, Mode, Palette},
};

const ENDING: &str = ".json";
const LARGEST_CORNERS: f64 = 16.0;
const LIGHTNESS_STEP: f32 = 0.02;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeFile {
    pub font: Option<String>,
    pub corners: Option<f32>,
    dark: Vec<(Part, Colour)>,
    light: Vec<(Part, Colour)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Base,
    FirstGlow,
    SecondGlow,
    Panel,
    Raised,
    Text,
    Muted,
    Accent,
    OnAccent,
}

const PARTS: [(&str, Part); 9] = [
    ("base", Part::Base),
    ("glow1", Part::FirstGlow),
    ("glow2", Part::SecondGlow),
    ("panel", Part::Panel),
    ("raised", Part::Raised),
    ("text", Part::Text),
    ("muted", Part::Muted),
    ("accent", Part::Accent),
    ("on_accent", Part::OnAccent),
];

impl ThemeFile {
    pub fn names(folder: &Path) -> Vec<String> {
        let files = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<_> = files
            .filter_map(|file| file.file_name().into_string().ok())
            .filter_map(|name| Some(name.strip_suffix(ENDING)?.to_owned()))
            .collect();
        names.sort();
        names
    }

    pub fn open(folder: &Path, name: &str) -> Option<Self> {
        let is_plain =
            Path::new(name).components().count() == 1 && !name.contains(['/', '\\', ':']);
        if !is_plain {
            return None;
        }
        let text = fs::read_to_string(folder.join(format!("{name}{ENDING}"))).ok()?;
        Self::parse(&text)
            .inspect_err(|error| tracing::warn!(%error, "a theme file is not readable"))
            .ok()
    }

    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let written: Map<String, Value> =
            serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
        let font = written.get("font").and_then(Value::as_str).map(str::trim);
        let corners = written.get("corners").and_then(Value::as_f64);
        Ok(Self {
            font: font.filter(|font| !font.is_empty()).map(str::to_owned),
            corners: corners.map(|size| size.clamp(0.0, LARGEST_CORNERS) as f32),
            dark: colours(written.get("dark")),
            light: colours(written.get("light")),
        })
    }

    pub fn dress(&self, plain: Palette, mode: Mode) -> Palette {
        let mut palette = plain;
        let colours = match mode {
            Mode::Dark => &self.dark,
            Mode::Light => &self.light,
        };
        for (part, colour) in colours {
            *palette.part(*part) = *colour;
        }
        readable(palette).unwrap_or_else(|| {
            let on_safe_grounds = Palette {
                text: palette.text,
                muted: palette.muted,
                accent: palette.accent,
                on_accent: palette.on_accent,
                ..plain
            };
            readable(on_safe_grounds).unwrap_or(plain)
        })
    }
}

impl Palette {
    fn part(&mut self, part: Part) -> &mut Colour {
        match part {
            Part::Base => &mut self.base,
            Part::FirstGlow => &mut self.first_glow,
            Part::SecondGlow => &mut self.second_glow,
            Part::Panel => &mut self.panel,
            Part::Raised => &mut self.raised,
            Part::Text => &mut self.text,
            Part::Muted => &mut self.muted,
            Part::Accent => &mut self.accent,
            Part::OnAccent => &mut self.on_accent,
        }
    }
}

fn colours(written: Option<&Value>) -> Vec<(Part, Colour)> {
    let colour = |name| Colour::from_hex(written?.get(name)?.as_str()?);
    PARTS
        .into_iter()
        .filter_map(|(name, part)| Some((part, colour(name)?)))
        .collect()
}

fn readable(mut palette: Palette) -> Option<Palette> {
    let grounds = palette.grounds();
    for text in [&mut palette.text, &mut palette.muted, &mut palette.accent] {
        *text = readable_on(*text, &grounds)?;
    }
    palette.on_accent = readable_on(palette.on_accent, &[palette.accent])?;
    Some(palette)
}

fn readable_on(text: Colour, grounds: &[Colour]) -> Option<Colour> {
    let is_readable = |text: &Colour| {
        grounds
            .iter()
            .all(|ground| text.contrast(*ground) >= LEAST_CONTRAST)
    };
    let Oklch {
        lightness,
        chroma,
        hue,
    } = text.oklch();
    let nearby = (1..=(1.0 / LIGHTNESS_STEP) as usize).flat_map(|step| {
        let apart = step as f32 * LIGHTNESS_STEP;
        [lightness + apart, lightness - apart]
            .into_iter()
            .filter(|lightness| (0.0..=1.0).contains(lightness))
            .map(move |lightness| {
                Oklch {
                    lightness,
                    chroma,
                    hue,
                }
                .colour()
            })
    });
    [text]
        .into_iter()
        .chain(nearby)
        .chain([Colour::WHITE, Colour::BLACK])
        .find(is_readable)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::theme::palette::Hues;

    fn plain(mode: Mode) -> Palette {
        Palette::new(mode, Hues::new(200.0, 40.0), 1.0)
    }

    #[test]
    fn good_colours_are_taken_as_they_are() {
        let file = json!({
            "font": " Georgia ",
            "corners": 40,
            "dark": { "base": "#101f14", "accent": "#a5e8b0" },
        });
        let file = ThemeFile::parse(&file.to_string()).unwrap();
        assert_eq!(file.font.as_deref(), Some("Georgia"));
        assert_eq!(file.corners, Some(16.0));
        let dressed = file.dress(plain(Mode::Dark), Mode::Dark);
        assert_eq!(dressed.base, Colour::from_hex("#101f14").unwrap());
        assert_eq!(dressed.accent, Colour::from_hex("#a5e8b0").unwrap());
        assert_eq!(dressed.panel, plain(Mode::Dark).panel);
        assert_eq!(
            file.dress(plain(Mode::Light), Mode::Light),
            plain(Mode::Light)
        );
    }

    #[test]
    fn the_example_in_the_documents_is_a_theme() {
        let page = include_str!("../../../../docs/themes.md");
        let (_, example) = page.split_once("```json").unwrap();
        let (example, _) = example.split_once("```").unwrap();
        let file = ThemeFile::parse(example).unwrap();
        assert_eq!(file.font.as_deref(), Some("Segoe UI"));
        assert_eq!(file.corners, Some(6.0));
        assert_eq!((file.dark.len(), file.light.len()), (4, 2));
        assert!(
            PARTS
                .iter()
                .all(|(name, _)| page.contains(&format!("`{name}`")))
        );
    }

    #[test]
    fn wrong_values_are_left_out() {
        let file = json!({
            "font": " ",
            "corners": "round",
            "dark": { "base": "red", "text": [1, 2], "later": "#ffffff" },
            "light": "#ffffff",
        });
        let file = ThemeFile::parse(&file.to_string()).unwrap();
        assert_eq!(file, ThemeFile::default());
        for broken in ["", "[]", "{"] {
            assert!(ThemeFile::parse(broken).is_err(), "{broken}");
        }
    }

    #[test]
    fn grounds_no_text_can_be_read_on_are_dropped() {
        let file = json!({ "dark": { "base": "#000000", "panel": "#ffffff" } });
        let file = ThemeFile::parse(&file.to_string()).unwrap();
        assert_eq!(file.dress(plain(Mode::Dark), Mode::Dark), plain(Mode::Dark));
    }

    proptest! {
        #[test]
        fn any_colours_end_up_readable(
            colours in prop::collection::vec((0..PARTS.len(), any::<[u8; 3]>()), 0..9),
        ) {
            let colours: Vec<_> = colours
                .into_iter()
                .map(|(part, bytes)| (PARTS[part].1, Colour::from_bytes(bytes)))
                .collect();
            let file = ThemeFile {
                dark: colours.clone(),
                light: colours,
                ..ThemeFile::default()
            };
            for mode in [Mode::Dark, Mode::Light] {
                prop_assert!(file.dress(plain(mode), mode).is_readable());
            }
        }

        #[test]
        fn any_text_is_a_theme_or_an_error(text in ".*") {
            let _ = ThemeFile::parse(&text);
        }
    }
}
