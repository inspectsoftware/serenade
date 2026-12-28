use serenade_core::{
    catalogue::{
        Category, CollectionKind, Continuation, Found, Header, Item, Page, PageLink, Shelf, Song,
        SongKind,
    },
    settings::ListKind,
};

use crate::router::Route;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub header: Option<Header>,
    pub chips: Vec<Category>,
    pub countries: Vec<String>,
    pub corrected: Option<String>,
    pub sections: Vec<Section>,
    pub next: Option<Continuation>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: Option<String>,
    pub is_best: bool,
    pub more: Option<PageLink>,
    pub items: Vec<Item>,
    pub next: Option<Continuation>,
    pub layout: Layout,
    pub sorted: Option<Sorted>,
    pub can_retry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Best,
    Strip { is_wide: bool },
    Cards { is_wide: bool },
    Picks,
    Rows,
    Tiles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    Title,
    Artist,
    Album,
    Plays,
    Length,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub by: Column,
    pub is_descending: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sorted {
    pub sort: Sort,
    order: Vec<usize>,
}

pub fn list_kind(route: &Route) -> Option<ListKind> {
    let link = match route {
        Route::Charts => return Some(ListKind::Charts),
        Route::Search { .. } => return Some(ListKind::Search),
        Route::Library(_) => return Some(ListKind::Library),
        Route::Liked => return Some(ListKind::Playlist),
        Route::Downloads => return Some(ListKind::Downloads),
        Route::Page(link) => link,
        _ => return None,
    };
    let id = link.id.as_str();
    let kinds = [
        ("MPREb_", ListKind::Album),
        ("VL", ListKind::Playlist),
        ("MPSP", ListKind::Podcast),
        ("UC", ListKind::Artist),
        ("MPLA", ListKind::Artist),
    ];
    let known = kinds.into_iter().find(|(start, _)| id.starts_with(start));
    known.map(|(_, kind)| kind)
}

impl Content {
    pub fn from_page(page: Page, kind: Option<ListKind>) -> Self {
        let is_only = page.shelves.len() == 1 && page.next.is_none();
        let shelves = page
            .shelves
            .into_iter()
            .filter(|shelf| !shelf.items.is_empty());
        Self {
            header: page.header,
            chips: page.chips,
            countries: page.countries,
            corrected: None,
            sections: shelves
                .map(|shelf| Section::new(shelf, kind, is_only))
                .collect(),
            next: page.next,
        }
    }

    pub fn from_found(found: Found) -> Self {
        let best = found.best.map(|item| Section {
            is_best: true,
            layout: Layout::Best,
            ..Section::untitled(vec![item])
        });
        let is_only = found.shelves.len() == 1 && best.is_none();
        let shelves = found
            .shelves
            .into_iter()
            .filter(|shelf| !shelf.items.is_empty());
        let kind = Some(ListKind::Search);
        Self {
            corrected: found.corrected,
            sections: best
                .into_iter()
                .chain(shelves.map(|shelf| Section::new(shelf, kind, is_only)))
                .collect(),
            next: found.next,
            ..Self::default()
        }
    }

    pub fn add(&mut self, more: Self) {
        self.sections.extend(more.sections);
        self.next = more.next;
    }

    pub fn is_empty(&self) -> bool {
        let has_cover = |header: &Header| header.cover.is_some();
        self.sections.is_empty() && !self.header.as_ref().is_some_and(has_cover)
    }
}

impl Section {
    fn new(shelf: Shelf, kind: Option<ListKind>, is_only: bool) -> Self {
        let layout = layout_of(&shelf.items, kind, is_only);
        Self {
            title: shelf.title,
            more: shelf.more,
            next: shelf.next,
            layout,
            ..Self::untitled(shelf.items)
        }
    }

    pub fn untitled(items: Vec<Item>) -> Self {
        Self {
            title: None,
            is_best: false,
            more: None,
            items,
            next: None,
            layout: Layout::Rows,
            sorted: None,
            can_retry: false,
        }
    }

    pub fn item(&self, place: usize) -> Option<&Item> {
        let index = match &self.sorted {
            Some(sorted) => *sorted.order.get(place)?,
            None => place,
        };
        self.items.get(index)
    }

    pub fn remove(&mut self, place: usize) -> Option<Item> {
        let index = match &self.sorted {
            Some(sorted) => *sorted.order.get(place)?,
            None => place,
        };
        if index >= self.items.len() {
            return None;
        }
        let item = self.items.remove(index);
        self.sort(self.sorted.as_ref().map(|sorted| sorted.sort));
        Some(item)
    }

    pub fn songs(&self) -> impl Iterator<Item = (usize, &Song)> {
        (0..self.items.len()).filter_map(|place| match self.item(place)? {
            Item::Song(song) => Some((place, song)),
            _ => None,
        })
    }

    pub fn has(&self, column: Column) -> bool {
        self.songs().any(|(_, song)| match column {
            Column::Title => true,
            Column::Artist => !song.artists.is_empty(),
            Column::Album => song.album.is_some(),
            Column::Plays => song.note.is_some(),
            Column::Length => song.duration.is_some(),
        })
    }

    pub fn sort(&mut self, sort: Option<Sort>) {
        self.sorted = sort.map(|sort| {
            let mut order: Vec<_> = (0..self.items.len()).collect();
            order.sort_by_cached_key(|index| Key::of(&self.items[*index], sort));
            Sorted { sort, order }
        });
    }
}

impl Sort {
    pub fn after_click(now: Option<Self>, by: Column) -> Option<Self> {
        let starts_descending = by == Column::Plays;
        match now {
            Some(now) if now.by == by && now.is_descending == starts_descending => Some(Self {
                by,
                is_descending: !starts_descending,
            }),
            Some(now) if now.by == by => None,
            _ => Some(Self {
                by,
                is_descending: starts_descending,
            }),
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Text(String),
    TextFromEnd(std::cmp::Reverse<String>),
    Number(i128),
    Unknown,
}

impl Key {
    fn of(item: &Item, sort: Sort) -> Self {
        let Item::Song(song) = item else {
            return Self::Unknown;
        };
        let text = match sort.by {
            Column::Title => Some(song.title.clone()),
            Column::Artist => song.artists.first().map(|artist| artist.name.clone()),
            Column::Album => song.album.as_ref().map(|album| album.name.clone()),
            Column::Plays | Column::Length => None,
        };
        let number = match sort.by {
            Column::Length => song.duration.map(|length| length.as_millis() as i128),
            Column::Plays => song.note.as_deref().and_then(count_in).map(i128::from),
            Column::Title | Column::Artist | Column::Album => None,
        };
        match (text.map(|text| text.to_lowercase()), number) {
            (Some(text), _) if sort.is_descending => Self::TextFromEnd(std::cmp::Reverse(text)),
            (Some(text), _) => Self::Text(text),
            (None, Some(number)) if sort.is_descending => Self::Number(-number),
            (None, Some(number)) => Self::Number(number),
            (None, None) => Self::Unknown,
        }
    }
}

fn count_in(note: &str) -> Option<u64> {
    let first = note.split_whitespace().next()?.replace(',', "");
    let (digits, factor) = match first.chars().last()? {
        'K' => (&first[..first.len() - 1], 1e3),
        'M' => (&first[..first.len() - 1], 1e6),
        'B' => (&first[..first.len() - 1], 1e9),
        _ => (first.as_str(), 1.0),
    };
    let number: f64 = digits.parse().ok()?;
    (number >= 0.0).then_some((number * factor).round() as u64)
}

fn layout_of(items: &[Item], kind: Option<ListKind>, is_only: bool) -> Layout {
    let songs = items.iter().filter(|item| matches!(item, Item::Song(_)));
    let song_count = songs.count();
    let has_only_videos = items.iter().all(|item| match item {
        Item::Song(song) => song.kind == SongKind::Video,
        _ => false,
    });
    if items.iter().all(|item| matches!(item, Item::Category(_))) {
        return Layout::Tiles;
    }
    let is_mixed = song_count < items.len();
    if song_count == 0 || (is_mixed && kind.is_none()) {
        return if is_only {
            Layout::Cards { is_wide: false }
        } else {
            Layout::Strip { is_wide: false }
        };
    }
    if is_mixed {
        return Layout::Rows;
    }
    match kind {
        None | Some(ListKind::Artist) if has_only_videos && is_only => {
            Layout::Cards { is_wide: true }
        }
        None | Some(ListKind::Artist) if has_only_videos => Layout::Strip { is_wide: true },
        None if !is_only => Layout::Picks,
        _ => Layout::Rows,
    }
}

pub fn is_round(item: &Item) -> bool {
    matches!(item, Item::Collection(collection) if collection.kind == CollectionKind::Artist)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serenade_core::{PageId, catalogue::Named};
    use serenade_innertube::parse;
    use serenade_testkit::{fixture, song};

    use super::*;

    fn page(name: &str, id: &str) -> Content {
        let route = Route::from(PageLink {
            id: PageId::parse(id).unwrap(),
            params: None,
        });
        let link = route.link().map(|link| link.id);
        let page = parse::page(&fixture(name), link.as_ref()).unwrap();
        Content::from_page(page, list_kind(&route))
    }

    fn layouts(content: &Content) -> Vec<Layout> {
        content
            .sections
            .iter()
            .map(|section| section.layout)
            .collect()
    }

    #[test]
    fn every_recorded_page_gets_a_fitting_layout() {
        let strip = Layout::Strip { is_wide: false };
        let videos = Layout::Strip { is_wide: true };
        let home = page("home", "FEmusic_home");
        assert!(layouts(&home).iter().all(|layout| *layout == strip));
        let album = page("album", "MPREb_7ltM34kr0mH");
        assert_eq!(layouts(&album), [Layout::Rows, strip]);
        let artist = page("artist", "UCRr1xG_2WIDs18a6cIiCxeA");
        assert_eq!(
            layouts(&artist)[..5],
            [Layout::Rows, strip, strip, videos, videos]
        );
        let explore = page("explore", "FEmusic_explore");
        assert_eq!(
            layouts(&explore),
            [Layout::Tiles, strip, Layout::Tiles, videos]
        );
        let playlist = page("playlist", "VLRDCLAK5uy");
        assert_eq!(layouts(&playlist), [Layout::Rows]);
    }

    #[test]
    fn a_search_starts_with_the_best_match() {
        let found = parse::search(&fixture("search")).unwrap();
        let content = Content::from_found(found);
        assert_eq!(layouts(&content), [Layout::Best, Layout::Rows]);
        let albums = parse::search(&fixture("search_albums")).unwrap();
        let cards = Layout::Cards { is_wide: false };
        assert_eq!(layouts(&Content::from_found(albums)), [cards]);
        let nothing = parse::search(&fixture("search_nothing")).unwrap();
        assert!(Content::from_found(nothing).is_empty());
    }

    #[test]
    fn counts_in_notes_become_numbers() {
        assert_eq!(count_in("869M plays"), Some(869_000_000));
        assert_eq!(count_in("7.8M views"), Some(7_800_000));
        assert_eq!(count_in("11K views • 2h ago"), Some(11_000));
        assert_eq!(count_in("1,204 views"), Some(1_204));
        for text in ["", "Dec 3", "K", "ünï plays", "-4 plays"] {
            assert_eq!(count_in(text), None, "{text}");
        }
    }

    #[test]
    fn unknown_values_stay_last_in_both_directions() {
        let with = |id, title: &str, seconds: Option<u64>| {
            let mut song = song(id);
            song.title = title.to_owned();
            song.duration = seconds.map(Duration::from_secs);
            song.artists = vec![Named {
                name: title.to_owned(),
                page: None,
            }];
            Item::Song(song)
        };
        let mut section = Section::untitled(vec![
            with("aaaaaaaaaaa", "b", Some(20)),
            with("bbbbbbbbbbb", "C", None),
            with("ccccccccccc", "a", Some(10)),
        ]);
        let mut titles = |sort| {
            section.sort(sort);
            let titles = section.songs().map(|(_, song)| song.title.clone());
            titles.collect::<String>()
        };
        let up = Sort::after_click(None, Column::Length);
        assert_eq!(titles(up), "abC");
        let down = Sort::after_click(up, Column::Length);
        assert_eq!(titles(down), "baC");
        assert_eq!(titles(Sort::after_click(down, Column::Length)), "bCa");
        let by_name = Sort::after_click(down, Column::Title);
        assert_eq!(titles(by_name), "abC");
        assert_eq!(titles(Sort::after_click(by_name, Column::Title)), "Cba");
    }
}
