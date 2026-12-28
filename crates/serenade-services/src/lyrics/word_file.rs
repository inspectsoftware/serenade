use serde::Deserialize;
use serenade_core::lyrics::{LARGEST_TEXT, LyricsText, TimedLine, TimedWord};

const ROOM_FOR_TIMES: usize = 16;

#[derive(Deserialize)]
struct WordFile {
    #[serde(default)]
    lines: Vec<Line>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    text: String,
    start_ms: Option<u32>,
    #[serde(default)]
    words: Vec<Word>,
}

#[derive(Deserialize)]
struct Word {
    #[serde(default)]
    text: String,
    start_ms: u32,
}

pub fn read(text: &str) -> Option<LyricsText> {
    if text.len() > LARGEST_TEXT * ROOM_FOR_TIMES {
        return None;
    }
    let file: WordFile = serde_saphyr::from_str(text).ok()?;
    LyricsText::timed(file.lines.into_iter().filter_map(timed).collect())
}

fn timed(line: Line) -> Option<TimedLine> {
    let start_ms = line.start_ms?;
    let mut text = String::new();
    let words: Vec<_> = line
        .words
        .iter()
        .map(|word| {
            text.push_str(&word.text);
            TimedWord {
                start_ms: word.start_ms,
                end_in_text: text.len(),
            }
        })
        .collect();
    let words_make_the_line = text.trim() == line.text.trim();
    Some(if words_make_the_line {
        TimedLine {
            start_ms,
            text,
            words,
        }
    } else {
        TimedLine {
            start_ms,
            text: line.text,
            words: Vec::new(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_their_times_are_read() {
        let text = "version: \"1.0\"\nmetadata:\n  title: Test\nlines:\n- text: \"Two words \"\n  start_ms: 1000\n  end_ms: 1900\n  words:\n  - text: \"Two \"\n    start_ms: 1000\n    end_ms: 1400\n  - text: \"words \"\n    start_ms: 1400\n- text: No words\n  start_ms: 2000\n- text: other text\n  start_ms: 3000\n  words:\n  - text: does not fit\n    start_ms: 3000\n- text: no time\n";
        let Some(LyricsText::Timed(lines)) = read(text) else {
            panic!("the file is right");
        };
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["Two words", "No words", "other text"]);
        let words: Vec<_> = lines[0]
            .words
            .iter()
            .map(|word| (word.start_ms, word.end_in_text))
            .collect();
        assert_eq!(words, [(1000, 4), (1400, 9)]);
        assert!(lines[2].words.is_empty());
    }

    #[test]
    fn a_broken_file_gives_nothing() {
        for text in ["", "lines: 5", "- a\n- b", "lines:\n- text: [", "\u{0}"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
