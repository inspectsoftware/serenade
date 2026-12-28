use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Div, Font, FontWeight, HighlightStyle, Hsla, IndentAdjustment, LineFragment,
    SharedString, StyledText, Window, div, font, prelude::*, px,
};

use super::u;
use crate::theme::Look;

const RIGHT_TO_LEFT: [Range<u32>; 5] = [
    0x0590..0x0900,
    0xFB1D..0xFE00,
    0xFE70..0xFF00,
    0x1_0800..0x1_1000,
    0x1_E800..0x1_F000,
];
const FROM_THE_RIGHT: char = '\u{202B}';
const END: char = '\u{202C}';
const ROOM_FOR_JOINED_LETTERS: f32 = 0.96;

pub struct Flowing {
    pub text: SharedString,
    pub size: f32,
    pub width: f32,
    pub weight: FontWeight,
    pub lit: Option<(usize, Hsla)>,
}

impl Flowing {
    pub fn draw(self, window: &Window, cx: &App) -> AnyElement {
        let block = div()
            .w(u(self.width))
            .text_size(u(self.size))
            .font_weight(self.weight);
        if !self.text.chars().any(is_right_to_left) {
            let lit = self.lit.map(|(until, colour)| (0..until, colour));
            return block.child(coloured(self.text, lit)).into_any_element();
        }
        let starts_right = starts_right(&self.text);
        let lines = self.lines(window, cx).into_iter().map(|line| {
            let words = self.text[line.clone()].trim_end();
            let lit = self.lit.and_then(|(until, colour)| {
                let end = until.min(line.start + words.len());
                (end > line.start).then(|| (end - line.start, colour))
            });
            let row = div().whitespace_nowrap();
            if starts_right {
                row.flex()
                    .flex_row_reverse()
                    .children(from_the_right(words, lit))
            } else {
                let lit = lit.map(|(until, colour)| (0..until, colour));
                row.child(coloured(words.to_owned().into(), lit))
            }
        });
        block
            .flex()
            .flex_col()
            .when(starts_right, |block| block.items_end())
            .children(lines)
            .into_any_element()
    }

    fn lines(&self, window: &Window, cx: &App) -> Vec<Range<usize>> {
        let font = Font {
            weight: self.weight,
            ..font(Look::of(cx).font.clone())
        };
        let pixels = |design: f32| u(design).to_pixels(window.rem_size());
        let mut wrapper = cx.text_system().line_wrapper(font, pixels(self.size));
        let width = pixels(self.width * ROOM_FOR_JOINED_LETTERS).max(px(1.0));
        let mut lines = Vec::new();
        let mut start = 0;
        for part in self.text.split_inclusive('\n') {
            let line = part.trim_end_matches('\n');
            let mut from = 0;
            let fragments = [LineFragment::text(line)];
            for end in wrapper
                .wrap_line(&fragments, width, IndentAdjustment::NoIndent)
                .map(|boundary| boundary.ix)
            {
                lines.push(start + from..start + end);
                from = end;
            }
            lines.push(start + from..start + line.len());
            start += part.len();
        }
        lines
    }
}

pub fn in_reading_order(text: &str) -> SharedString {
    if starts_right(text) {
        format!("{FROM_THE_RIGHT}{text}{END}").into()
    } else {
        text.to_owned().into()
    }
}

fn from_the_right(words: &str, lit: Option<(usize, Hsla)>) -> Vec<Div> {
    let piece = |text: &str| div().child(format!("{FROM_THE_RIGHT}{text}{END}"));
    let Some((until, colour)) = lit else {
        return vec![piece(words)];
    };
    let (sung, rest) = words.split_at(end_of_sung(words, until));
    vec![piece(sung).text_color(colour), piece(rest)]
}

fn end_of_sung(words: &str, until: usize) -> usize {
    let (before, after) = words.split_at(until);
    let is_left_to_right = |letter: Option<char>| letter.is_some_and(|it| !is_right_to_left(it));
    let splits_left_to_right = is_left_to_right(before.chars().rfind(|it| it.is_alphabetic()))
        && is_left_to_right(after.chars().find(|it| it.is_alphabetic()));
    let until = if splits_left_to_right {
        until + after.find(is_right_to_left).unwrap_or(after.len())
    } else {
        until
    };
    words[..until].trim_end().len()
}

fn coloured(text: SharedString, lit: Option<(Range<usize>, Hsla)>) -> StyledText {
    StyledText::new(text).with_highlights(lit.map(|(range, colour)| {
        let style = HighlightStyle {
            color: Some(colour),
            ..HighlightStyle::default()
        };
        (range, style)
    }))
}

fn starts_right(text: &str) -> bool {
    let first = text.chars().find(|letter| letter.is_alphabetic());
    first.is_some_and(is_right_to_left)
}

fn is_right_to_left(letter: char) -> bool {
    let code = u32::from(letter);
    RIGHT_TO_LEFT.iter().any(|range| range.contains(&code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_letter_decides_the_side() {
        assert!(starts_right("“שלום” world"));
        assert!(starts_right("1. مرحبا"));
        assert!(!starts_right("Hello שלום"));
        assert!(!starts_right("うっせぇわ"));
        assert!(!starts_right("♪ 123"));
    }

    #[test]
    fn words_of_another_language_light_up_together() {
        let line = "שלום big world שלום";
        let sung = |until: &str| &line[..end_of_sung(line, until.len())];
        assert_eq!(sung("שלום "), "שלום");
        assert_eq!(sung("שלום big "), "שלום big world");
        assert_eq!(sung("שלום big world "), "שלום big world");
        assert_eq!(sung(line), line);
        assert_eq!(
            end_of_sung("שלום big world", "שלום big ".len()),
            "שלום big world".len()
        );
    }
}
