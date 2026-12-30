use gpui_kit::{AbsoluteLength, DefiniteLength, Length};

use super::u;

/// Every size a text may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSize {
    Tiny,
    Small,
    Note,
    Body,
    Strong,
    Head,
    Section,
    Title,
    Page,
}

/// Every distance between and inside the parts of a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Hair,
    Tight,
    Close,
    Near,
    Part,
    Block,
    Wide,
    Vast,
}

impl TextSize {
    pub const fn design_pixels(self) -> f32 {
        match self {
            Self::Tiny => 11.0,
            Self::Small => 12.0,
            Self::Note => 13.0,
            Self::Body => 14.0,
            Self::Strong => 16.0,
            Self::Head => 18.0,
            Self::Section => 20.0,
            Self::Title => 24.0,
            Self::Page => 30.0,
        }
    }
}

impl Space {
    pub const fn design_pixels(self) -> f32 {
        match self {
            Self::Hair => 2.0,
            Self::Tight => 4.0,
            Self::Close => 6.0,
            Self::Near => 8.0,
            Self::Part => 12.0,
            Self::Block => 16.0,
            Self::Wide => 24.0,
            Self::Vast => 32.0,
        }
    }
}

impl From<TextSize> for AbsoluteLength {
    fn from(size: TextSize) -> Self {
        u(size.design_pixels()).into()
    }
}

impl From<Space> for DefiniteLength {
    fn from(space: Space) -> Self {
        u(space.design_pixels()).into()
    }
}

impl From<Space> for Length {
    fn from(space: Space) -> Self {
        u(space.design_pixels()).into()
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    const SIZED: [&str; 15] = [
        "text_size",
        "gap",
        "gap_x",
        "gap_y",
        "p",
        "px",
        "py",
        "pt",
        "pb",
        "pl",
        "pr",
        "mt",
        "mb",
        "ml",
        "mr",
    ];

    fn sources(folder: &Path, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else {
                let text = fs::read_to_string(&path).unwrap();
                found.push((path.display().to_string(), text));
            }
        }
    }

    #[test]
    fn views_take_text_sizes_and_distances_from_the_scale() {
        let mut files = Vec::new();
        for folder in ["src/views", "src/ui"] {
            let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
            sources(&folder, &mut files);
        }
        let bare = |line: &str| {
            SIZED.iter().any(|name| {
                let start = format!(".{name}(u(");
                let value = line.split_once(&start).map(|(_, value)| value);
                value.is_some_and(|value| value.starts_with(|first: char| first.is_ascii_digit()))
            })
        };
        let mut found = Vec::new();
        for (file, text) in &files {
            let lines = text.lines().zip(1..).filter(|(line, _)| bare(line));
            found.extend(lines.map(|(line, number)| format!("{file}:{number}: {}", line.trim())));
        }
        assert!(files.len() > 40);
        assert!(found.is_empty(), "{found:#?}");
    }
}
