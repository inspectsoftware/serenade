use std::ops::Range;

const PRE_SKIP: Range<usize> = 10..12;
const FRAMES_PER_HALF_MILLISECOND: u64 = 24;

pub fn pre_skip(head: Option<&[u8]>) -> u64 {
    let bytes = head.and_then(|head| head.get(PRE_SKIP));
    bytes.map_or(0, |bytes| {
        u64::from(u16::from_le_bytes([bytes[0], bytes[1]]))
    })
}

pub fn frames_in(packet: &[u8]) -> u64 {
    let Some(first) = packet.first() else {
        return 0;
    };
    let size = usize::from(first >> 3 & 3);
    let half_milliseconds = match first >> 3 {
        0..12 => [20, 40, 80, 120][size],
        12..16 => [20, 40][size & 1],
        _ => [5, 10, 20, 40][size],
    };
    let count = match first & 3 {
        0 => 1,
        3 => packet.get(1).map_or(0, |byte| u64::from(byte & 0x3F)),
        _ => 2,
    };
    half_milliseconds * count * FRAMES_PER_HALF_MILLISECOND
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_lengths_follow_the_first_byte() {
        assert_eq!(frames_in(&[0xFC]), 960);
        assert_eq!(frames_in(&[0xE0]), 120);
        assert_eq!(frames_in(&[0xFD]), 1_920);
        assert_eq!(frames_in(&[0xFF, 3]), 2_880);
        assert_eq!(frames_in(&[0x08]), 960);
        assert_eq!(frames_in(&[0x18]), 2_880);
        assert_eq!(frames_in(&[0x68]), 960);
        assert_eq!(frames_in(&[]), 0);
        assert_eq!(frames_in(&[0xFF]), 0);
    }

    #[test]
    fn a_short_head_skips_nothing() {
        assert_eq!(pre_skip(Some(b"OpusHead\x01\x02\x38\x01")), 312);
        assert_eq!(pre_skip(Some(b"OpusHead")), 0);
        assert_eq!(pre_skip(None), 0);
    }
}
