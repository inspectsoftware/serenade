use std::io::{self, Read, Seek, SeekFrom};

use bytes::Bytes;
use symphonia::core::io::MediaSource;

use super::{Pieces, Stop, no_data};

pub struct FileReader {
    pieces: Pieces,
    stop: Stop,
    length: u64,
    at: u64,
    part: Option<(u64, Bytes)>,
}

impl FileReader {
    pub fn new(pieces: Pieces, length: u64, stop: Stop) -> Self {
        Self {
            pieces,
            stop,
            length,
            at: 0,
            part: None,
        }
    }

    pub fn last_bytes(mut self, count: u64) -> io::Result<Vec<u8>> {
        let start = self.length.saturating_sub(count);
        self.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        self.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn part_here(&mut self) -> io::Result<Option<&[u8]>> {
        let at = self.at;
        let is_inside =
            |(start, bytes): &(u64, Bytes)| (*start..*start + bytes.len() as u64).contains(&at);
        if !self.part.as_ref().is_some_and(is_inside) {
            let Some((number, start)) = self.pieces.file_range(at) else {
                return Ok(None);
            };
            let bytes = self.pieces.part(number, &self.stop).map_err(no_data)?;
            self.part = bytes.map(|bytes| (start, bytes));
        }
        Ok(self
            .part
            .as_ref()
            .and_then(|(start, bytes)| bytes.get((at - start) as usize..)))
    }
}

impl Read for FileReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(here) = self.part_here()? else {
            return Ok(0);
        };
        let count = here.len().min(buffer.len());
        buffer[..count].copy_from_slice(&here[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for FileReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
        };
        self.at = target.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl MediaSource for FileReader {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.length)
    }
}
