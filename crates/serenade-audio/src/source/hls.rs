use std::{
    io::{self, Read, Seek, SeekFrom},
    time::Duration,
};

use bytes::{Buf, Bytes};
use serenade_core::SecretUrl;
use serenade_net::{BROWSER, Call, Net, NetError};
use symphonia::core::io::MediaSource;
use url::Url;

use super::{NoData, Pieces, Stop, no_data};

const AUDIO_GROUP: &str = "234";
const ID3_HEADER: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub url: SecretUrl,
    pub start: Duration,
}

pub async fn get(net: &Net, url: &SecretUrl) -> Result<Bytes, NetError> {
    let call = Call::get(url.expose().clone())
        .header("user-agent", BROWSER)?
        .only_once();
    Ok(net.send(call).await?.body)
}

pub async fn segments(net: &Net, url: &SecretUrl) -> Result<Option<Vec<Segment>>, NetError> {
    let overview = get(net, url).await?;
    let Some(list) = audio_list(&String::from_utf8_lossy(&overview), url.expose()) else {
        return Ok(None);
    };
    let text = get(net, &SecretUrl::new(list.clone())).await?;
    let segments = read_segments(&String::from_utf8_lossy(&text), &list);
    Ok((!segments.is_empty()).then_some(segments))
}

fn audio_list(overview: &str, base: &Url) -> Option<Url> {
    let wanted = format!("GROUP-ID=\"{AUDIO_GROUP}\"");
    let line = overview
        .lines()
        .filter(|line| line.starts_with("#EXT-X-MEDIA:") && line.contains("TYPE=AUDIO"))
        .find(|line| line.contains(&wanted))?;
    let (_, rest) = line.split_once("URI=\"")?;
    base.join(rest.split_once('"')?.0).ok()
}

fn read_segments(list: &str, base: &Url) -> Vec<Segment> {
    let (mut segments, mut start, mut length) = (Vec::new(), Duration::ZERO, Duration::ZERO);
    for line in list.lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            let seconds = info.split(',').next().and_then(|text| text.parse().ok());
            length = seconds
                .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
                .unwrap_or_default();
        } else if !line.is_empty()
            && !line.starts_with('#')
            && let Ok(url) = base.join(line)
        {
            segments.push(Segment {
                url: SecretUrl::new(url),
                start,
            });
            start += length;
        }
    }
    segments
}

pub struct SegmentReader {
    pieces: Pieces,
    stop: Stop,
    next: usize,
    rest: Bytes,
}

impl SegmentReader {
    pub fn at(pieces: Pieces, time: Duration, stop: Stop) -> Result<(Self, Duration), NoData> {
        let (next, start) = pieces.segment_at(time, &stop)?;
        let reader = Self {
            pieces,
            stop,
            next,
            rest: Bytes::new(),
        };
        Ok((reader, start))
    }
}

impl Read for SegmentReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.rest.is_empty() {
            let part = self.pieces.part(self.next, &self.stop).map_err(no_data)?;
            let Some(part) = part else {
                return Ok(0);
            };
            self.rest = without_tag(part);
            self.next += 1;
        }
        let count = self.rest.len().min(buffer.len());
        self.rest.copy_to_slice(&mut buffer[..count]);
        Ok(count)
    }
}

impl Seek for SegmentReader {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl MediaSource for SegmentReader {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

fn without_tag(segment: Bytes) -> Bytes {
    let Some(header) = segment.get(..ID3_HEADER).filter(|h| h.starts_with(b"ID3")) else {
        return segment;
    };
    let length = header[6..]
        .iter()
        .fold(0, |size, byte| size << 7 | usize::from(byte & 0x7F));
    segment.slice((ID3_HEADER + length).min(segment.len())..)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVERVIEW: &str = r#"#EXTM3U
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MEDIA:URI="https://manifest.googlevideo.com/low.m3u8",TYPE=AUDIO,GROUP-ID="233",NAME="Default"
#EXT-X-MEDIA:URI="https://manifest.googlevideo.com/api/itag/234/index.m3u8",TYPE=AUDIO,GROUP-ID="234",NAME="Default"
#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO="234"
https://manifest.googlevideo.com/video.m3u8
"#;

    fn base() -> Url {
        "https://manifest.googlevideo.com/a/b.m3u8".parse().unwrap()
    }

    #[test]
    fn the_better_audio_list_is_chosen() {
        let list = audio_list(OVERVIEW, &base()).unwrap();
        assert_eq!(list.path(), "/api/itag/234/index.m3u8");
        assert!(audio_list("#EXTM3U\n", &base()).is_none());
    }

    #[test]
    fn segments_know_when_they_start() {
        let list = "#EXTM3U\n#EXTINF:5.015,\nhttps://r1.googlevideo.com/seg/0\r\n\
                    #EXTINF:4.5,title\n../c/1\n#EXT-X-ENDLIST\n";
        let segments = read_segments(list, &base());
        let starts: Vec<_> = segments.iter().map(|s| s.start.as_millis()).collect();
        assert_eq!(starts, [0, 5015]);
        assert_eq!(segments[1].url.expose().path(), "/c/1");
        assert!(read_segments("<html>", &base()).len() <= 1);
        assert!(read_segments("", &base()).is_empty());
    }

    #[test]
    fn the_tag_before_the_sound_is_cut_off() {
        let tagged = |length: u8, rest: &[u8]| {
            let mut bytes = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, length];
            bytes.extend(rest);
            Bytes::from(bytes)
        };
        assert_eq!(without_tag(tagged(2, b"xxsound")), "sound");
        assert_eq!(without_tag(tagged(90, b"short")), "");
        assert_eq!(without_tag(Bytes::from_static(b"sound")), "sound");
    }
}
