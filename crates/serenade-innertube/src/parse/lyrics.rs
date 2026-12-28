use serde_json::Value;
use serenade_core::{
    PageId,
    lyrics::{Lyrics, LyricsSource, LyricsText, TimedLine},
};

use super::{find_all, queue::tab};
use crate::TubeError;

const NOTHING: [&str; 2] = ["musicMessageModel", "messageRenderer"];

pub fn lyrics_page(answer: &Value) -> Option<PageId> {
    tab(answer, "MPLY")
}

pub fn lyrics(answer: &Value) -> Result<Option<Lyrics>, TubeError> {
    let contents = &answer["contents"];
    let first = |key| find_all(contents, key).into_iter().next();
    let (text, credit) = if let Some(data) = first("timedLyricsData") {
        let lines = data.as_array().map_or(&[][..], Vec::as_slice);
        let text = if lines.iter().all(|line| line.get("cueRange").is_some()) {
            LyricsText::timed(lines.iter().filter_map(timed).collect())
        } else {
            LyricsText::plain(&joined(lines))
        };
        (text, first("sourceMessage").and_then(Value::as_str))
    } else if let Some(shelf) = first("musicDescriptionShelfRenderer") {
        let text = shelf["description"]["runs"][0]["text"].as_str();
        let credit = shelf["footer"]["runs"][0]["text"].as_str();
        (text.and_then(LyricsText::plain), credit)
    } else if NOTHING.into_iter().any(|key| first(key).is_some()) {
        return Ok(None);
    } else {
        return Err(TubeError::Changed("the lyrics are missing"));
    };
    Ok(text.map(|text| Lyrics {
        source: LyricsSource::YouTube,
        credit: credit.map(source_name),
        text,
    }))
}

fn timed(line: &Value) -> Option<TimedLine> {
    Some(TimedLine {
        start_ms: number(&line["cueRange"]["startTimeMilliseconds"])?,
        text: text(line).to_owned(),
        words: Vec::new(),
    })
}

fn joined(lines: &[Value]) -> String {
    lines.iter().map(text).collect::<Vec<_>>().join("\n")
}

fn text(line: &Value) -> &str {
    line["lyricLine"].as_str().unwrap_or_default()
}

fn number(value: &Value) -> Option<u32> {
    match value {
        Value::String(text) => text.parse().ok(),
        other => other.as_u64()?.try_into().ok(),
    }
}

fn source_name(message: &str) -> String {
    let name = message.split_once(": ").map_or(message, |(_, name)| name);
    name.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn on_android(model: Value) -> Value {
        json!({"contents": {"elementRenderer": {"newElement": {"type": {"componentType": {
            "model": model
        }}}}}})
    }

    fn with_lines(lines: Value) -> Value {
        on_android(json!({"timedLyricsModel": {"lyricsData": {
            "timedLyricsData": lines,
            "sourceMessage": "Source: Somebody",
        }}}))
    }

    fn cue(text: &str, start: &str) -> Value {
        json!({
            "lyricLine": text,
            "cueRange": {"startTimeMilliseconds": start, "endTimeMilliseconds": "0"},
        })
    }

    #[test]
    fn timed_lines_keep_their_times() {
        let answer = with_lines(json!([cue("♪", "0"), cue("one", "1500")]));
        let lyrics = lyrics(&answer).unwrap().unwrap();
        assert_eq!(lyrics.credit.as_deref(), Some("Somebody"));
        let LyricsText::Timed(lines) = lyrics.text else {
            panic!("they have times");
        };
        assert!(lines[0].is_break());
        assert_eq!((lines[1].start_ms, lines[1].text.as_str()), (1500, "one"));
    }

    #[test]
    fn lines_without_times_are_plain() {
        let answer =
            with_lines(json!([{"lyricLine": "one"}, {"lyricLine": ""}, {"lyricLine": "two"}]));
        let expected = ["one", "", "two"].map(str::to_owned);
        let found = lyrics(&answer).unwrap().unwrap();
        assert_eq!(found.text, LyricsText::Plain(expected.into()));
    }

    #[test]
    fn the_web_form_is_read_too() {
        let answer = json!({"contents": {"sectionListRenderer": {"contents": [
            {"musicDescriptionShelfRenderer": {
                "description": {"runs": [{"text": "one\ntwo"}]},
                "footer": {"runs": [{"text": "Source: Somebody"}]},
            }},
        ]}}});
        let found = lyrics(&answer).unwrap().unwrap();
        let expected = ["one", "two"].map(str::to_owned);
        assert_eq!(found.text, LyricsText::Plain(expected.into()));
        assert_eq!(found.credit.as_deref(), Some("Somebody"));
    }

    #[test]
    fn no_lyrics_and_an_unknown_answer_are_different() {
        let none = on_android(json!({"musicMessageModel": {"text": "Not available"}}));
        assert_eq!(lyrics(&none).unwrap(), None);
        let changed = on_android(json!({"brandNewModel": {}}));
        assert!(matches!(lyrics(&changed), Err(TubeError::Changed(_))));
    }
}
