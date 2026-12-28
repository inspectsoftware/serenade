use serenade_core::catalogue::{Header, Item, Listing, PageLink, Shelf, Song};

use super::Tube;
use crate::TubeError;

const MOST_SONGS: usize = 5_000;

impl Tube {
    /// Loads every page of an album or a playlist.
    pub async fn whole_list(&self, link: &PageLink) -> Result<Listing, TubeError> {
        let page = self.page(link).await?;
        let header = page.header;
        let header = header.ok_or(TubeError::Changed("the list has no header"))?;
        let mut is_whole = page.skipped.is_empty();
        let mut songs = Vec::new();
        let mut rows = page.shelves.into_iter().find(|shelf| shelf.title.is_none());
        while let Some(shelf) = rows.take() {
            let before = songs.len();
            let next = shelf.next.clone();
            songs.extend(songs_of(shelf));
            let Some(next) = next else { break };
            if songs.len() == before || songs.len() >= MOST_SONGS {
                is_whole = false;
                break;
            }
            let more = self.more_of_page(next).await?;
            is_whole &= more.skipped.is_empty() && !more.shelves.is_empty();
            rows = more.shelves.into_iter().next();
        }
        Ok(Listing {
            about: header.as_collection(link),
            hidden: total(&header)
                .filter(|_| is_whole)
                .map(|total| total.saturating_sub(songs.len())),
            songs,
        })
    }
}

fn songs_of(shelf: Shelf) -> impl Iterator<Item = Song> {
    shelf.items.into_iter().filter_map(|item| match item {
        Item::Song(song) => Some(song),
        Item::Collection(_) | Item::Category(_) => None,
    })
}

fn total(header: &Header) -> Option<usize> {
    header.notes.iter().find_map(|note| {
        let (number, what) = note.split_once(' ')?;
        let is_total = ["song", "songs", "track", "tracks"].contains(&what);
        is_total.then(|| number.replace(',', "").parse().ok())?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_of_songs_is_found_between_the_other_notes() {
        let total = |notes: &[&str]| {
            total(&Header {
                title: String::new(),
                by: Vec::new(),
                notes: notes.iter().map(|note| (*note).to_owned()).collect(),
                description: None,
                cover: None,
                explicit: false,
                plays: None,
                radio: None,
                tie: None,
            })
        };
        let long = ["Playlist", "2026", "124M views", "1,561 tracks", "3 days"];
        assert_eq!(total(&long), Some(1561));
        assert_eq!(total(&["Album", "2001", "1 song", "4 minutes"]), Some(1));
        assert_eq!(total(&["Playlist", "2026", "About 40 songs"]), None);
        assert_eq!(total(&["Playlist", "12 views"]), None);
    }
}
