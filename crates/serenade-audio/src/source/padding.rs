use std::ops::Range;

const BLOCK_GROUP: u8 = 0xA0;
const BLOCK: u32 = 0xA1;
const DISCARD_PADDING: u32 = 0x75A2;
const FRAMES_PER_MILLISECOND: i64 = 48;
const NANOSECONDS_PER_MILLISECOND: i64 = 1_000_000;

pub(super) const TAIL: u64 = 128 * 1024;

pub fn frames_to_drop_at_the_end(tail: &[u8]) -> usize {
    (0..tail.len())
        .rev()
        .filter(|at| tail[*at] == BLOCK_GROUP)
        .find_map(|at| padding_of_group(tail, at + 1))
        .map_or(0, to_frames)
}

fn padding_of_group(bytes: &[u8], at: usize) -> Option<i64> {
    let mut inside = element_body(bytes, at)?;
    let (mut has_block, mut padding) = (false, None);
    while !inside.is_empty() {
        let (id, length) = id(bytes.get(inside.clone())?)?;
        let body = element_body(bytes, inside.start + length)?;
        if body.end > inside.end {
            return None;
        }
        match id {
            BLOCK => has_block = true,
            DISCARD_PADDING => padding = signed(&bytes[body.clone()]),
            _ => {}
        }
        inside.start = body.end;
    }
    has_block.then_some(padding).flatten()
}

fn element_body(bytes: &[u8], at: usize) -> Option<Range<usize>> {
    let first = *bytes.get(at)?;
    let length = first.leading_zeros() as usize + 1;
    if length > 8 {
        return None;
    }
    let marker = 1u64 << (8 - length);
    let size = bytes
        .get(at + 1..at + length)?
        .iter()
        .fold(u64::from(first) & (marker - 1), |size, byte| {
            size << 8 | u64::from(*byte)
        });
    let start = at + length;
    let end = start.checked_add(usize::try_from(size).ok()?)?;
    (end <= bytes.len()).then_some(start..end)
}

fn id(bytes: &[u8]) -> Option<(u32, usize)> {
    let length = bytes.first()?.leading_zeros() as usize + 1;
    if length > 4 {
        return None;
    }
    let id = bytes
        .get(..length)?
        .iter()
        .fold(0, |id, byte| id << 8 | u32::from(*byte));
    Some((id, length))
}

fn signed(bytes: &[u8]) -> Option<i64> {
    let first = *bytes.first()?;
    if bytes.len() > 8 {
        return None;
    }
    let start = i64::from(first.cast_signed());
    Some(
        bytes[1..]
            .iter()
            .fold(start, |number, byte| number << 8 | i64::from(*byte)),
    )
}

fn to_frames(nanoseconds: i64) -> usize {
    let scaled = nanoseconds.saturating_mul(FRAMES_PER_MILLISECOND);
    let rounded = scaled.saturating_add(NANOSECONDS_PER_MILLISECOND / 2);
    usize::try_from(rounded / NANOSECONDS_PER_MILLISECOND).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use serenade_testkit::tone;

    use super::*;

    fn group(inside: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0x1F, 0x43, BLOCK_GROUP, 0x80 | inside.len() as u8];
        bytes.extend(inside);
        bytes
    }

    #[test]
    fn a_real_file_names_its_padding() {
        assert_eq!(frames_to_drop_at_the_end(&tone("a.webm")), 285);
    }

    #[test]
    fn the_measured_song_loses_308_frames() {
        assert_eq!(to_frames(6_416_667), 308);
    }

    #[test]
    fn nothing_is_dropped_without_a_valid_group() {
        let padding = [0x75, 0xA2, 0x83, 0x5A, 0x99, 0x5C];
        let block = [0xA1, 0x82, 1, 2];
        let with_block = group(&[&block[..], &padding[..]].concat());
        assert_eq!(frames_to_drop_at_the_end(&with_block), 285);
        assert_eq!(frames_to_drop_at_the_end(&group(&padding)), 0);
        assert_eq!(frames_to_drop_at_the_end(&group(&block)), 0);
        assert_eq!(
            frames_to_drop_at_the_end(&with_block[..with_block.len() - 1]),
            0
        );
        assert_eq!(frames_to_drop_at_the_end(&[]), 0);
        assert_eq!(frames_to_drop_at_the_end(&[BLOCK_GROUP; 64]), 0);
    }

    #[test]
    fn a_negative_padding_drops_nothing() {
        let group = group(&[0xA1, 0x81, 1, 0x75, 0xA2, 0x81, 0xFF]);
        assert_eq!(frames_to_drop_at_the_end(&group), 0);
    }
}
