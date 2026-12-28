use std::io;

use serenade_core::{SecretUrl, stream::Why};
use serenade_net::{Net, NetError, piece};
use serenade_store::{SLOT, SongFile};
use tokio::task::spawn_blocking;

#[derive(Debug, thiserror::Error)]
pub enum CannotDownload {
    #[error("the address does not give the song: {0:?}")]
    Stream(Why),
    #[error("no connection")]
    Line,
    #[error("the song cannot be written: {0}")]
    Disk(#[from] io::Error),
}

#[derive(Clone)]
pub struct Downloads(Net);

impl Downloads {
    pub fn new(net: Net) -> Self {
        Self(net)
    }

    /// Fetches the first missing part of a song into its file.
    pub async fn next_part(&self, url: &SecretUrl, file: &SongFile) -> Result<(), CannotDownload> {
        let Some(slot) = file.missing_slot() else {
            return Ok(());
        };
        let start = slot as u64 * SLOT;
        let range = start..(start + SLOT).min(file.length());
        let wanted = range.end - range.start;
        let answer = piece(&self.0, url.expose(), range).await;
        let bytes = answer.map_err(|error| why(&error, slot))?;
        if bytes.len() as u64 != wanted {
            return Err(CannotDownload::Stream(Why::Cut));
        }
        let file = file.clone();
        let written = spawn_blocking(move || file.write(slot, &[bytes])).await;
        Ok(written.map_err(io::Error::other)??)
    }
}

fn why(error: &NetError, slot: usize) -> CannotDownload {
    match error {
        NetError::Offline | NetError::TimedOut | NetError::Failed(_) | NetError::Status(500..) => {
            CannotDownload::Line
        }
        NetError::Status(_) if slot > 0 => CannotDownload::Stream(Why::Cut),
        _ => CannotDownload::Stream(Why::Refused),
    }
}

#[cfg(test)]
mod tests {
    use serenade_core::stream::StreamSource;
    use serenade_testkit::{SoundServer, Trouble, song};

    use super::*;

    const LENGTH: usize = 2 * SLOT as usize + 700;

    #[test]
    fn a_song_arrives_part_by_part_and_goes_on_where_it_stopped() {
        let server = SoundServer::start();
        let sound: Vec<u8> = (0..LENGTH).map(|at| (at * 31 / 7) as u8).collect();
        let stream = server.file("x", sound.clone());
        let file = server.songs().save(&song("00000000001"), &stream, vec![]);
        let file = file.unwrap().unwrap();
        let net = Net::with_stand_in(server.address()).unwrap();
        let downloads = Downloads::new(net);
        let StreamSource::File { url, .. } = &stream.source else {
            unreachable!()
        };
        let next = || {
            let part = downloads.next_part(url, &file);
            server.runtime().block_on(part)
        };
        next().unwrap();
        assert!(file.has(0) && !file.is_complete());
        for (trouble, why) in [
            (Trouble::HalfOfThePiece, Why::Cut),
            (Trouble::Status(403), Why::Cut),
        ] {
            server.trouble("x", trouble);
            let error = next().unwrap_err();
            assert!(matches!(error, CannotDownload::Stream(it) if it == why));
        }
        server.trouble("x", Trouble::Status(503));
        assert!(matches!(next(), Err(CannotDownload::Line)));
        server.no_trouble("x");
        next().unwrap();
        next().unwrap();
        assert!(file.is_complete());
        let slots = (0..3).flat_map(|slot| file.read(slot).unwrap());
        assert!(slots.eq(sound));
        let asked = server.asked().len();
        next().unwrap();
        assert_eq!(server.asked().len(), asked);
    }
}
