use std::collections::HashMap;

use serenade_core::{
    PageId, PlaylistId, VideoId,
    account::{Opinion, Tie, Wish},
    catalogue::{Item, Page, Song},
};

type Subject = (&'static str, String);

/// What the listener thinks of songs and wants of lists and artists. A wish counts at once,
/// long before YouTube has heard of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Standing {
    opinions: HashMap<VideoId, Opinion>,
    wishes: HashMap<Subject, Held>,
}

#[derive(Clone, Debug, PartialEq)]
struct Held {
    wish: Wish,
    is_waiting: bool,
}

impl Standing {
    pub fn new(
        opinions: impl IntoIterator<Item = (VideoId, Opinion)>,
        waiting: impl IntoIterator<Item = Wish>,
    ) -> Self {
        let mut standing = Self {
            opinions: opinions.into_iter().collect(),
            wishes: HashMap::new(),
        };
        waiting.into_iter().for_each(|wish| standing.want(wish));
        standing
    }

    /// The opinion on a song, if anything has told it yet.
    pub fn known_opinion(&self, song: &VideoId) -> Option<Opinion> {
        match self.wish("opinion", song.as_str()) {
            Some(Wish::Opinion { opinion, .. }) => Some(*opinion),
            _ => self.opinions.get(song).copied(),
        }
    }

    pub fn opinion_of(&self, song: &Song) -> Opinion {
        self.known_opinion(&song.id)
            .or(song.marks.opinion)
            .unwrap_or_default()
    }

    pub fn is_kept(&self, song: &Song) -> Option<bool> {
        let seen = song.marks.library.as_ref()?.is_kept;
        match self.wish("keep", song.id.as_str()) {
            Some(Wish::Keep { is_kept, .. }) => Some(*is_kept),
            _ => Some(seen),
        }
    }

    pub fn is_saved(&self, list: &PlaylistId, seen: bool) -> bool {
        match self.wish("save", list.as_str()) {
            Some(Wish::Save { is_saved, .. }) => *is_saved,
            _ => seen,
        }
    }

    pub fn is_followed(&self, channel: &PageId, seen: bool) -> bool {
        match self.wish("follow", channel.as_str()) {
            Some(Wish::Follow { is_followed, .. }) => *is_followed,
            _ => seen,
        }
    }

    pub fn want(&mut self, wish: Wish) {
        let held = Held {
            wish,
            is_waiting: true,
        };
        self.wishes.insert(subject(&held.wish), held);
    }

    pub fn set_opinion(&mut self, song: &VideoId, opinion: Opinion) {
        self.opinions.insert(song.clone(), opinion);
    }

    /// YouTube made the change; until a fresh page shows it, the wish tells the truth.
    pub fn was_done(&mut self, wish: &Wish) {
        let subject = subject(wish);
        if let Wish::Opinion { song, opinion } = wish {
            self.set_opinion(song, *opinion);
            self.wishes.retain(|_, held| held.wish != *wish);
        } else if let Some(held) = self.wishes.get_mut(&subject)
            && held.wish == *wish
        {
            held.is_waiting = false;
        }
    }

    pub fn was_refused(&mut self, wish: &Wish) {
        self.wishes.retain(|_, held| held.wish != *wish);
    }

    /// Takes what a fresh page tells and returns the opinions that are new.
    pub fn learn(&mut self, page: &Page) -> Vec<(VideoId, Opinion)> {
        let items = || page.shelves.iter().flat_map(|shelf| &shelf.items);
        let of_page = page.header.iter().filter_map(|header| header.tie.as_ref());
        let of_cards = items().filter_map(|item| match item {
            Item::Collection(collection) => collection.tie.as_ref(),
            _ => None,
        });
        for tie in of_page.chain(of_cards) {
            match tie {
                Tie::Saving { list, .. } => self.forget_done("save", list.as_str()),
                Tie::Following { channel, .. } => self.forget_done("follow", channel.as_str()),
                Tie::Owning { .. } => {}
            }
        }
        self.learn_songs(items().filter_map(|item| match item {
            Item::Song(song) => Some(song),
            _ => None,
        }))
    }

    pub fn learn_songs<'a>(
        &mut self,
        songs: impl IntoIterator<Item = &'a Song>,
    ) -> Vec<(VideoId, Opinion)> {
        let mut news = Vec::new();
        for song in songs {
            if song.marks.library.is_some() {
                self.forget_done("keep", song.id.as_str());
            }
            let Some(opinion) = song.marks.opinion else {
                continue;
            };
            let before = self.opinions.insert(song.id.clone(), opinion);
            if before.unwrap_or_default() != opinion {
                news.push((song.id.clone(), opinion));
            }
        }
        news
    }

    fn wish(&self, kind: &'static str, target: &str) -> Option<&Wish> {
        let held = self.wishes.get(&(kind, target.to_owned()))?;
        Some(&held.wish)
    }

    fn forget_done(&mut self, kind: &'static str, target: &str) {
        let subject = (kind, target.to_owned());
        if self
            .wishes
            .get(&subject)
            .is_some_and(|held| !held.is_waiting)
        {
            self.wishes.remove(&subject);
        }
    }
}

fn subject(wish: &Wish) -> Subject {
    let (kind, target) = wish.subject();
    (kind, target.to_owned())
}

#[cfg(test)]
mod tests {
    use serenade_core::{
        account::{LibraryMark, Marks},
        catalogue::{Header, Shelf, SongKind},
    };

    use super::*;

    fn song(opinion: Option<Opinion>, is_kept: bool) -> Song {
        Song {
            id: VideoId::parse("gAjR4_CbPpQ").unwrap(),
            title: String::new(),
            artists: Vec::new(),
            album: None,
            duration: None,
            cover: None,
            kind: SongKind::Song,
            explicit: false,
            playable: true,
            note: None,
            counterpart: None,
            marks: Marks {
                opinion,
                library: Some(LibraryMark {
                    is_kept,
                    adds: "add".into(),
                    removes: "remove".into(),
                }),
                ..Marks::default()
            },
        }
    }

    fn page(song: Song, is_saved: bool) -> Page {
        Page {
            header: Some(Header {
                title: String::new(),
                by: Vec::new(),
                notes: Vec::new(),
                description: None,
                cover: None,
                explicit: false,
                plays: None,
                radio: None,
                tie: Some(Tie::Saving {
                    list: list(),
                    is_saved,
                }),
            }),
            chips: Vec::new(),
            countries: Vec::new(),
            shelves: vec![Shelf {
                title: None,
                more: None,
                items: vec![Item::Song(song)],
                next: None,
            }],
            next: None,
            skipped: Vec::new(),
        }
    }

    fn list() -> PlaylistId {
        PlaylistId::parse("PL0123456789").unwrap()
    }

    fn like(opinion: Opinion) -> Wish {
        let song = song(None, false).id;
        Wish::Opinion { song, opinion }
    }

    #[test]
    fn a_wish_counts_until_youtube_answers_and_the_answer_stays() {
        let mut standing = Standing::default();
        let row = song(Some(Opinion::Disliked), false);
        assert_eq!(standing.opinion_of(&row), Opinion::Disliked);
        standing.want(like(Opinion::Liked));
        let learned = standing.learn(&page(row.clone(), false));
        assert_eq!(learned, [(row.id.clone(), Opinion::Disliked)]);
        assert_eq!(standing.opinion_of(&row), Opinion::Liked);
        standing.was_done(&like(Opinion::Neutral));
        assert_eq!(standing.opinion_of(&row), Opinion::Liked);
        standing.was_done(&like(Opinion::Liked));
        assert_eq!(standing.known_opinion(&row.id), Some(Opinion::Liked));
        assert_eq!(standing.learn(&page(row.clone(), false)).len(), 1);
        assert_eq!(standing.opinion_of(&row), Opinion::Disliked);
    }

    #[test]
    fn a_refused_wish_shows_what_was_before() {
        let row = song(None, false);
        let mut standing = Standing::new([(row.id.clone(), Opinion::Liked)], []);
        standing.want(like(Opinion::Disliked));
        assert_eq!(standing.opinion_of(&row), Opinion::Disliked);
        standing.was_refused(&like(Opinion::Disliked));
        assert_eq!(standing.opinion_of(&row), Opinion::Liked);
    }

    #[test]
    fn a_fresh_page_is_believed_once_the_change_is_made() {
        let save = Wish::Save {
            list: list(),
            is_saved: true,
        };
        let row = song(None, false);
        let keep = Wish::Keep {
            song: row.id.clone(),
            is_kept: true,
            token: "add".into(),
        };
        let mut standing = Standing::new([], [save.clone(), keep.clone()]);
        standing.learn(&page(row.clone(), false));
        assert!(standing.is_saved(&list(), false));
        assert_eq!(standing.is_kept(&row), Some(true));
        standing.was_done(&save);
        standing.was_done(&keep);
        assert!(standing.is_saved(&list(), false));
        standing.learn(&page(row.clone(), false));
        assert!(!standing.is_saved(&list(), false));
        assert_eq!(standing.is_kept(&row), Some(false));
    }
}
