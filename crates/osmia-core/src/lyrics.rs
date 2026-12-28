use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const LARGEST_TEXT: usize = 256 * 1024;
pub const SHIFT_STEP_MS: i32 = 50;
pub const LARGEST_SHIFT_MS: i32 = 10_000;

const LONGEST_SONG_MS: u32 = 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LyricsSource {
    YouTube,
    Lrclib,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub source: LyricsSource,
    pub credit: Option<String>,
    pub text: LyricsText,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LyricsText {
    Timed(Vec<TimedLine>),
    Plain(Vec<String>),
    Instrumental,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedLine {
    pub start_ms: u32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<TimedWord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedWord {
    pub start_ms: u32,
    pub end_in_text: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shift(i32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sung {
    pub line: Option<usize>,
    pub until_in_text: usize,
}

impl LyricsText {
    pub fn timed(lines: Vec<TimedLine>) -> Option<Self> {
        let size: usize = lines.iter().map(|line| line.text.len()).sum();
        if size > LARGEST_TEXT {
            return None;
        }
        let mut lines: Vec<_> = lines
            .into_iter()
            .filter(|line| line.start_ms <= LONGEST_SONG_MS)
            .map(TimedLine::tidy)
            .collect();
        lines.sort_by_key(|line| line.start_ms);
        lines.dedup_by(|later, earlier| {
            let is_same_moment = later.start_ms == earlier.start_ms;
            if is_same_moment {
                earlier.join(later);
            }
            is_same_moment
        });
        lines.dedup_by(|later, earlier| later.is_break() && earlier.is_break());
        let has_words = lines.iter().any(|line| !line.is_break());
        has_words.then_some(Self::Timed(lines))
    }

    pub fn plain(text: &str) -> Option<Self> {
        if text.len() > LARGEST_TEXT {
            return None;
        }
        let mut lines: Vec<String> = text.lines().map(|line| line.trim().to_owned()).collect();
        lines.dedup_by(|later, earlier| later.is_empty() && earlier.is_empty());
        if lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        if lines.first().is_some_and(String::is_empty) {
            lines.remove(0);
        }
        (!lines.is_empty()).then_some(Self::Plain(lines))
    }

    pub fn is_timed(&self) -> bool {
        matches!(self, Self::Timed(_))
    }

    pub fn has_word_times(&self) -> bool {
        matches!(self, Self::Timed(lines) if lines.iter().any(|line| !line.words.is_empty()))
    }

    pub fn sung_at(&self, at: Duration) -> Sung {
        let Self::Timed(lines) = self else {
            return Sung::default();
        };
        let at = whole_ms(at);
        let Some(line) = count_until(lines, at, |line| line.start_ms).checked_sub(1) else {
            return Sung::default();
        };
        let TimedLine { words, text, .. } = &lines[line];
        let until_in_text = if words.is_empty() {
            text.len()
        } else {
            let sung = count_until(words, at, |word| word.start_ms);
            sung.checked_sub(1)
                .map_or(0, |word| words[word].end_in_text)
        };
        Sung {
            line: Some(line),
            until_in_text,
        }
    }

    pub fn next_change_after(&self, at: Duration) -> Option<Duration> {
        let Self::Timed(lines) = self else {
            return None;
        };
        let at = whole_ms(at);
        let next = count_until(lines, at, |line| line.start_ms);
        let line = lines.get(next).map(|line| line.start_ms);
        let word = next.checked_sub(1).and_then(|now| {
            let words = &lines[now].words;
            let word = words.get(count_until(words, at, |word| word.start_ms))?;
            Some(word.start_ms)
        });
        let change = line.into_iter().chain(word).min()?;
        Some(Duration::from_millis(change.into()))
    }
}

impl TimedLine {
    pub fn is_break(&self) -> bool {
        self.text.is_empty()
    }

    fn tidy(mut self) -> Self {
        if !self.text.chars().any(char::is_alphanumeric) {
            self.text.clear();
            self.words.clear();
            return self;
        }
        let before = self.text.len() - self.text.trim_start().len();
        self.text = self.text.trim().to_owned();
        let length = self.text.len();
        for word in &mut self.words {
            word.end_in_text = word.end_in_text.saturating_sub(before).min(length);
            while !self.text.is_char_boundary(word.end_in_text) {
                word.end_in_text += 1;
            }
        }
        self.words.sort_by_key(|word| word.end_in_text);
        let mut last = 0;
        for word in &mut self.words {
            last = last.max(word.start_ms);
            word.start_ms = last;
        }
        self
    }

    fn join(&mut self, other: &mut Self) {
        if self.is_break() {
            std::mem::swap(self, other);
        } else if !other.is_break() && other.text != self.text {
            self.text = format!("{}\n{}", self.text, other.text);
            self.words.clear();
        }
    }
}

impl Shift {
    pub fn from_ms(ms: i32) -> Self {
        Self(ms.clamp(-LARGEST_SHIFT_MS, LARGEST_SHIFT_MS))
    }

    pub fn ms(self) -> i32 {
        self.0
    }

    pub fn later(self, ms: i32) -> Self {
        Self::from_ms(self.0.saturating_add(ms))
    }

    pub fn to_lyrics(self, song: Duration) -> Duration {
        moved(song, -self.0)
    }

    pub fn to_song(self, lyrics: Duration) -> Duration {
        moved(lyrics, self.0)
    }
}

fn moved(at: Duration, ms: i32) -> Duration {
    let by = Duration::from_millis(ms.unsigned_abs().into());
    if ms < 0 {
        at.saturating_sub(by)
    } else {
        at + by
    }
}

fn whole_ms(at: Duration) -> u32 {
    u32::try_from(at.as_millis()).unwrap_or(u32::MAX)
}

fn count_until<T>(moments: &[T], at: u32, start: impl Fn(&T) -> u32) -> usize {
    moments.partition_point(|moment| start(moment) <= at)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn line(start_ms: u32, text: &str) -> TimedLine {
        TimedLine {
            start_ms,
            text: text.to_owned(),
            words: Vec::new(),
        }
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn lines_are_sorted_and_breaks_are_kept_once() {
        let text = LyricsText::timed(vec![
            line(3000, "third "),
            line(0, "♪"),
            line(500, " "),
            line(1000, " first"),
            line(1000, "premier"),
            line(1000, "♪"),
            line(u32::MAX, "never"),
        ]);
        let expected = vec![
            line(0, ""),
            line(1000, "first\npremier"),
            line(3000, "third"),
        ];
        assert_eq!(text, Some(LyricsText::Timed(expected)));
        assert_eq!(LyricsText::timed(vec![line(0, "♪"), line(9, "...")]), None);
        assert_eq!(LyricsText::timed(Vec::new()), None);
    }

    #[test]
    fn too_much_text_is_refused() {
        let long = "la ".repeat(LARGEST_TEXT);
        assert_eq!(LyricsText::plain(&long), None);
        assert_eq!(LyricsText::timed(vec![line(0, &long)]), None);
    }

    #[test]
    fn plain_text_keeps_one_empty_line_between_verses() {
        let text = LyricsText::plain("\n\n one\r\ntwo \n\n\n three\n\n");
        let expected = ["one", "two", "", "three"].map(str::to_owned);
        assert_eq!(text, Some(LyricsText::Plain(expected.into())));
        assert_eq!(LyricsText::plain(" \n\n"), None);
    }

    #[test]
    fn the_sung_part_follows_the_time() {
        let mut words = line(1000, " two words");
        words.words = [(1000, 5), (1400, 10)]
            .map(|(start_ms, end_in_text)| TimedWord {
                start_ms,
                end_in_text,
            })
            .into();
        let text = LyricsText::timed(vec![words, line(2000, "next")]).unwrap();
        let sung = |at| {
            let sung = text.sung_at(ms(at));
            (sung.line, sung.until_in_text)
        };
        assert_eq!(sung(999), (None, 0));
        assert_eq!(sung(1000), (Some(0), 4));
        assert_eq!(sung(1400), (Some(0), 9));
        assert_eq!(sung(2000), (Some(1), 4));
        let next = |at| text.next_change_after(ms(at));
        assert_eq!(next(0), Some(ms(1000)));
        assert_eq!(next(1000), Some(ms(1400)));
        assert_eq!(next(1400), Some(ms(2000)));
        assert_eq!(next(2000), None);
    }

    #[test]
    fn a_shift_moves_lyrics_later_and_has_a_limit() {
        let shift = Shift::default().later(250);
        assert_eq!(shift.to_lyrics(ms(1000)), ms(750));
        assert_eq!(shift.to_song(ms(750)), ms(1000));
        assert_eq!(shift.to_lyrics(ms(100)), Duration::ZERO);
        assert_eq!(shift.later(i32::MAX).ms(), LARGEST_SHIFT_MS);
        assert_eq!(Shift::from_ms(-99_999).ms(), -LARGEST_SHIFT_MS);
    }

    fn any_line() -> impl Strategy<Value = TimedLine> {
        let words = prop::collection::vec((0..9000_u32, 0..40_usize), 0..5);
        ((0..9000_u32), "[ aé♪字\n]{0,12}", words).prop_map(|(start_ms, text, words)| TimedLine {
            start_ms,
            text,
            words: words
                .into_iter()
                .map(|(start_ms, end_in_text)| TimedWord {
                    start_ms,
                    end_in_text,
                })
                .collect(),
        })
    }

    proptest! {
        #[test]
        fn every_moment_has_a_place_and_changes_come_in_order(
            lines in prop::collection::vec(any_line(), 0..12),
            at in 0..10_000_u64,
        ) {
            if let Some(text) = LyricsText::timed(lines) {
                let LyricsText::Timed(lines) = &text else { unreachable!() };
                prop_assert!(lines.is_sorted_by(|a, b| a.start_ms < b.start_ms));
                let sung = text.sung_at(ms(at));
                if let Some(line) = sung.line {
                    prop_assert!(lines[line].text.is_char_boundary(sung.until_in_text));
                }
                if let Some(next) = text.next_change_after(ms(at)) {
                    prop_assert!(next > ms(at));
                    let nothing_between = text.sung_at(next - ms(1));
                    prop_assert_eq!(nothing_between, sung);
                }
            }
        }
    }
}
