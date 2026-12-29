const SAMPLES: u32 = 4;
const TOP: f32 = 0.2;
const BOTTOM: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Previous,
    Play,
    Pause,
    Next,
}

impl Glyph {
    /// How much of each pixel is covered, row by row, from 0 to 255.
    pub fn drawn(self, side: u32) -> Vec<u8> {
        let dots = side * SAMPLES;
        let place = |dot: u32| (dot as f32 + 0.5) / dots as f32;
        let mut hits = vec![0; (side * side) as usize];
        for down in 0..dots {
            for across in 0..dots {
                if self.covers(place(across), place(down)) {
                    hits[(down / SAMPLES * side + across / SAMPLES) as usize] += 1;
                }
            }
        }
        let all = SAMPLES * SAMPLES;
        hits.into_iter()
            .map(|hit| (hit * 255 / all) as u8)
            .collect()
    }

    fn covers(self, x: f32, y: f32) -> bool {
        match self {
            Self::Previous => Self::Next.covers(1.0 - x, y),
            Self::Play => arrow(x, y, 0.27, 0.83),
            Self::Pause => bar(x, y, 0.26, 0.42) || bar(x, y, 0.58, 0.74),
            Self::Next => arrow(x, y, 0.2, 0.68) || bar(x, y, 0.69, 0.8),
        }
    }
}

fn bar(x: f32, y: f32, left: f32, right: f32) -> bool {
    (left..right).contains(&x) && (TOP..BOTTOM).contains(&y)
}

fn arrow(x: f32, y: f32, back: f32, tip: f32) -> bool {
    let half = (BOTTOM - TOP) / 2.0;
    let from_the_middle = (y - 0.5).abs() / half;
    x >= back && x < back + (tip - back) * (1.0 - from_the_middle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(glyph: Glyph) -> Vec<String> {
        let drawn = glyph.drawn(8);
        let row = |row: &[u8]| {
            let shade = |covered: &u8| match covered {
                0..64 => ' ',
                64..192 => '+',
                _ => '#',
            };
            row.iter().map(shade).collect()
        };
        drawn.chunks(8).map(row).collect()
    }

    #[test]
    fn previous_is_next_from_behind() {
        let backwards = |row: &String| row.chars().rev().collect::<String>();
        let next = picture(Glyph::Next);
        let previous: Vec<_> = picture(Glyph::Previous).iter().map(backwards).collect();
        assert_eq!(previous, next);
    }

    #[test]
    fn a_pause_has_two_bars_and_play_points_right() {
        let pause = picture(Glyph::Pause);
        assert_eq!(pause[4], "  #  #  ", "{pause:#?}");
        let play = picture(Glyph::Play);
        let covered = |row: &String| row.trim_end().len();
        assert!(covered(&play[4]) > covered(&play[2]), "{play:#?}");
        assert!(play[0].trim().is_empty() && play[7].trim().is_empty());
    }
}
