use serenade_core::lyrics::{LyricsText, TimedLine, TimedWord};

const OFFSET: &str = "[offset:";

pub fn read(text: &str) -> Option<LyricsText> {
    let mut lines = Vec::new();
    let mut sooner_by = 0;
    for line in text.lines() {
        let mut rest = line.trim_start();
        if let Some(offset) = rest.strip_prefix(OFFSET) {
            let number = offset.trim_end().trim_end_matches(']').trim();
            sooner_by = number.parse::<i64>().unwrap_or(0);
            continue;
        }
        let mut starts = Vec::new();
        while let Some((start, after)) = stamp(rest, '[', ']') {
            starts.push(start);
            rest = after.trim_start_matches(' ');
        }
        for start in starts {
            lines.push(timed_line(start, rest));
        }
    }
    for line in &mut lines {
        line.start_ms = moved(line.start_ms, sooner_by);
        for word in &mut line.words {
            word.start_ms = moved(word.start_ms, sooner_by);
        }
    }
    LyricsText::timed(lines)
}

fn timed_line(start_ms: u32, marked: &str) -> TimedLine {
    let mut line = TimedLine {
        start_ms,
        ..TimedLine::default()
    };
    let mut sung_from = None;
    let mut rest = marked;
    loop {
        let next = rest.match_indices('<').find_map(|(place, _)| {
            let (start, after) = stamp(&rest[place..], '<', '>')?;
            Some((place, start, after))
        });
        let (words, following) = match next {
            Some((place, start, after)) => (&rest[..place], Some((start, after))),
            None => (rest, None),
        };
        line.text.push_str(words);
        if let Some(start_ms) = sung_from
            && !words.trim().is_empty()
        {
            line.words.push(TimedWord {
                start_ms,
                end_in_text: line.text.len(),
            });
        }
        let Some((start, after)) = following else {
            return line;
        };
        (sung_from, rest) = (Some(start), after);
    }
}

fn stamp(text: &str, open: char, close: char) -> Option<(u32, &str)> {
    let (time, after) = text.strip_prefix(open)?.split_once(close)?;
    let (minutes, seconds) = time.split_once(':')?;
    let (seconds, part) = seconds.split_once(['.', ':']).unwrap_or((seconds, ""));
    let minutes: u32 = digits(minutes)?;
    let seconds: u32 = digits(seconds)?;
    let part_ms = if part.is_empty() {
        0
    } else {
        let first_three = part.get(..part.len().min(3))?;
        let scale = [100, 10, 1][first_three.len() - 1];
        digits(first_three)? * scale
    };
    let ms = minutes.checked_mul(60)?.checked_add(seconds)?;
    Some((ms.checked_mul(1000)?.checked_add(part_ms)?, after))
}

fn digits(text: &str) -> Option<u32> {
    let is_number = !text.is_empty() && text.bytes().all(|letter| letter.is_ascii_digit());
    is_number.then(|| text.parse().ok())?
}

fn moved(start_ms: u32, sooner_by: i64) -> u32 {
    let moved = i64::from(start_ms).saturating_sub(sooner_by).max(0);
    u32::try_from(moved).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn lines(text: &str) -> Vec<TimedLine> {
        match read(text) {
            Some(LyricsText::Timed(lines)) => lines,
            _ => Vec::new(),
        }
    }

    fn starts(text: &str) -> Vec<(u32, String)> {
        let lines = lines(text).into_iter();
        lines.map(|line| (line.start_ms, line.text)).collect()
    }

    #[test]
    fn stamps_come_in_many_forms() {
        let found = starts(
            "[ar:Somebody]\n[00:01.5]a\n[00:02.25] b\n[0:03.125]c\n[00:04]d\n[00:05:50]e\n[61:00.00]f",
        );
        let times: Vec<_> = found.iter().map(|(start, _)| *start).collect();
        assert_eq!(times, [1500, 2250, 3125, 4000, 5500, 3_660_000]);
        assert_eq!(found[1].1, "b");
    }

    #[test]
    fn a_repeated_line_has_several_stamps() {
        let found = starts("[00:30.00][00:10.00]again\n[00:20.00]once\nno stamp\n[00:xx]broken");
        let expected = [(10_000, "again"), (20_000, "once"), (30_000, "again")];
        assert_eq!(
            found,
            expected.map(|(start, text)| (start, text.to_owned()))
        );
    }

    #[test]
    fn an_offset_moves_every_line_sooner() {
        let found = starts("[offset:+500]\n[00:01.00]a\n[00:00.20]b");
        assert_eq!(found, [(0, "b".to_owned()), (500, "a".to_owned())]);
    }

    #[test]
    fn words_can_have_their_own_times() {
        let found = lines("[00:01.00]<00:01.00>two <00:01.40>words<00:02.00>\n[00:03.00]I <3 you");
        assert_eq!(found[0].text, "two words");
        let words: Vec<_> = found[0]
            .words
            .iter()
            .map(|word| (word.start_ms, word.end_in_text))
            .collect();
        assert_eq!(words, [(1000, 4), (1400, 9)]);
        assert_eq!(found[1].text, "I <3 you");
        assert!(found[1].words.is_empty());
    }

    proptest! {
        #[test]
        fn no_text_breaks_the_reader(text in "([\\[<]?[0-9:.é♪]{0,8}[\\]>]?[ a字\n]{0,3}){0,20}") {
            let found = lines(&text);
            prop_assert!(found.is_sorted_by_key(|line| line.start_ms));
        }
    }
}
