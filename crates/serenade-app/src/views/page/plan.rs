use std::{collections::BTreeSet, ops::Range};

use super::{
    content::{Column, Content, Layout, Section},
    downloads::STATE,
};
use crate::ui::TextSize;

pub const GAP: f32 = 16.0;
pub const PICK_GAP: f32 = 14.0;
pub const PICKS_IN_COLUMN: usize = 4;
pub const ROW: f32 = 56.0;
pub const COMPACT_ROW: f32 = 28.0;
pub const TABLE_HEAD: f32 = 32.0;
pub const TILE: f32 = 46.0;
pub const TILE_GAP: f32 = 10.0;
pub const CARD_TEXT: f32 = 50.0;
pub const ABOUT_LINE: f32 = 20.0;
pub const BEST: f32 = 112.0;

const LARGEST_CARD: f32 = 160.0;
const LARGEST_WIDE_CARD: f32 = 260.0;
const LEAST_PICK: f32 = 272.0;
const LEAST_TILE: f32 = 150.0;
const TILE_ROWS_IN_SHELF: usize = 3;
const TITLE: f32 = 44.0;
pub const UNDER_SECTION: f32 = 24.0;
const CHIPS: f32 = 52.0;
const ABOVE_PAGE: f32 = 24.0;
pub const PLAIN_HEADER: f32 = 40.0;
const HEADER_LABELS_FIT: f32 = 700.0;
const LARGE_HEADER_FITS: f32 = 560.0;
const HEADER_BUTTONS_FIT: f32 = 500.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Header,
    About,
    Chips,
    Downloading,
    Corrected,
    Title(usize),
    Best(usize),
    Strip(usize),
    Picks(usize),
    Cells { section: usize, items: Range<usize> },
    TableHead(usize),
    Row { section: usize, place: usize },
    NoSongs,
    AllHidden,
    More,
    Space,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub lines: Vec<Line>,
    pub heights: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub width: f32,
    pub is_compact: bool,
    pub has_chips: bool,
    pub has_download_state: bool,
    pub about_lines: usize,
    pub has_more: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Columns {
    pub artist: bool,
    pub album: bool,
    pub plays: bool,
    pub length: bool,
}

pub fn card_columns(width: f32, is_wide: bool) -> usize {
    let largest = if is_wide {
        LARGEST_WIDE_CARD
    } else {
        LARGEST_CARD
    };
    ((width + GAP) / (largest + GAP)).ceil().max(2.0) as usize
}

pub fn cell(width: f32, columns: usize, gap: f32) -> f32 {
    (width - gap * (columns - 1) as f32) / columns as f32
}

fn cover_height(card: f32, is_wide: bool) -> f32 {
    if is_wide { card * 9.0 / 16.0 } else { card }
}

pub fn pick_columns(width: f32) -> usize {
    (((width + PICK_GAP) / (LEAST_PICK + PICK_GAP)) as usize).max(1)
}

pub fn tile_columns(width: f32) -> usize {
    (((width + TILE_GAP) / (LEAST_TILE + TILE_GAP)) as usize).max(1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderShape {
    pub height: f32,
    pub cover: f32,
    pub gap: f32,
    pub title: TextSize,
    pub has_labels: bool,
    pub has_every_button: bool,
}

impl HeaderShape {
    pub fn fitting(width: f32) -> Self {
        let has_every_button = width >= HEADER_BUTTONS_FIT;
        if width >= LARGE_HEADER_FITS {
            return Self {
                height: 180.0,
                cover: 180.0,
                gap: 22.0,
                title: TextSize::Page,
                has_labels: width >= HEADER_LABELS_FIT,
                has_every_button,
            };
        }
        Self {
            height: 144.0,
            cover: if has_every_button { 144.0 } else { 96.0 },
            gap: if has_every_button { 22.0 } else { 16.0 },
            title: TextSize::Title,
            has_labels: false,
            has_every_button,
        }
    }
}

impl Columns {
    pub fn fitting(section: &Section, width: f32, is_album: bool) -> Self {
        Self {
            artist: section.has(Column::Artist) && width >= 380.0,
            album: !is_album && section.has(Column::Album) && width >= 620.0,
            plays: section.has(Column::Plays) && width >= 560.0,
            length: section.has(Column::Length) && width >= 360.0,
        }
    }
}

impl Plan {
    pub fn new(content: &Content, room: Room, hidden: &BTreeSet<String>) -> Self {
        let mut plan = Self::default();
        plan.add(Line::Space, ABOVE_PAGE);
        if let Some(header) = &content.header {
            let height = match header.cover {
                Some(_) => HeaderShape::fitting(room.width).height,
                None => PLAIN_HEADER,
            };
            plan.add(Line::Header, height + UNDER_SECTION);
        }
        if room.about_lines > 0 {
            let text = room.about_lines as f32 * ABOUT_LINE;
            plan.add(Line::About, text + UNDER_SECTION);
        }
        if room.has_chips {
            plan.add(Line::Chips, CHIPS);
        }
        if room.has_download_state {
            plan.add(Line::Downloading, STATE + UNDER_SECTION);
        }
        if content.corrected.is_some() {
            plan.add(Line::Corrected, TITLE);
        }
        let is_hidden = |section: &Section| {
            let title = section.title.as_ref();
            title.is_some_and(|title| hidden.contains(title))
        };
        let sections = content.sections.iter().enumerate();
        let shown = sections.filter(|(_, section)| !is_hidden(section));
        let mut shows_any = false;
        for (number, section) in shown {
            plan.add_section(number, section, room);
            shows_any = true;
        }
        if room.has_more {
            plan.add(Line::More, ROW * 2.0);
        } else if content.sections.is_empty() {
            plan.add(Line::NoSongs, ROW);
        } else if !shows_any {
            plan.add(Line::AllHidden, ROW * 2.0);
        }
        plan
    }

    fn add(&mut self, line: Line, height: f32) {
        self.lines.push(line);
        self.heights.push(height);
    }

    fn add_section(&mut self, number: usize, section: &Section, room: Room) {
        if section.title.is_some() || section.is_best {
            self.add(Line::Title(number), TITLE);
        }
        let count = section.items.len();
        match section.layout {
            Layout::Best => self.add(Line::Best(number), BEST),
            Layout::Strip { is_wide } => {
                let card = cell(room.width, card_columns(room.width, is_wide), GAP);
                self.add(Line::Strip(number), cover_height(card, is_wide) + CARD_TEXT);
            }
            Layout::Cards { is_wide } => {
                let columns = card_columns(room.width, is_wide);
                let card = cell(room.width, columns, GAP);
                let height = cover_height(card, is_wide) + CARD_TEXT + GAP;
                self.add_cells(number, count, columns, height);
            }
            Layout::Picks => {
                let rows = count.min(PICKS_IN_COLUMN) as f32;
                self.add(Line::Picks(number), rows * ROW);
            }
            Layout::Tiles => {
                let columns = tile_columns(room.width);
                let shown = match section.more {
                    Some(_) => count.min(columns * TILE_ROWS_IN_SHELF),
                    None => count,
                };
                self.add_cells(number, shown, columns, TILE + TILE_GAP);
            }
            Layout::Rows => {
                if room.is_compact {
                    self.add(Line::TableHead(number), TABLE_HEAD);
                }
                let height = if room.is_compact { COMPACT_ROW } else { ROW };
                for place in 0..count {
                    let line = Line::Row {
                        section: number,
                        place,
                    };
                    self.add(line, height);
                }
            }
        }
        self.add(Line::Space, UNDER_SECTION);
    }

    fn add_cells(&mut self, section: usize, count: usize, columns: usize, height: f32) {
        for first in (0..count).step_by(columns) {
            let items = first..(first + columns).min(count);
            self.add(Line::Cells { section, items }, height);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    pub section: usize,
    pub item: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

impl Line {
    fn cells(&self, content: &Content) -> Option<(usize, Range<usize>)> {
        match self {
            Self::Best(section) | Self::Strip(section) | Self::Picks(section) => {
                Some((*section, 0..content.sections[*section].items.len()))
            }
            Self::Cells { section, items } => Some((*section, items.clone())),
            Self::Row { section, place } => Some((*section, *place..*place + 1)),
            _ => None,
        }
    }
}

impl Plan {
    pub fn line_of(&self, at: At, content: &Content) -> Option<usize> {
        self.lines.iter().position(|line| {
            line.cells(content)
                .is_some_and(|(section, items)| section == at.section && items.contains(&at.item))
        })
    }

    pub fn first(&self, content: &Content) -> Option<At> {
        self.ends(content).next()
    }

    pub fn moved(&self, from: At, to: Move, content: &Content) -> Option<At> {
        let line = self.line_of(from, content)?;
        let (section, items) = self.lines[line].cells(content)?;
        let is_picks = matches!(self.lines[line], Line::Picks(_));
        let in_line = |item| Some(At { section, item }).filter(|at: &At| items.contains(&at.item));
        match to {
            Move::First => self.ends(content).next(),
            Move::Last => self.ends(content).next_back(),
            Move::Left if is_picks => in_line(from.item.wrapping_sub(PICKS_IN_COLUMN)),
            Move::Right if is_picks => in_line(from.item + PICKS_IN_COLUMN),
            Move::Left => in_line(from.item.wrapping_sub(1)),
            Move::Right => in_line(from.item + 1),
            Move::Up if is_picks && !from.item.is_multiple_of(PICKS_IN_COLUMN) => {
                in_line(from.item - 1)
            }
            Move::Down
                if is_picks
                    && from.item % PICKS_IN_COLUMN + 1 < PICKS_IN_COLUMN
                    && items.contains(&(from.item + 1)) =>
            {
                in_line(from.item + 1)
            }
            Move::Up => self.beside(
                self.lines[..line].iter().rev(),
                from.item - items.start,
                content,
            ),
            Move::Down => self.beside(
                self.lines[line + 1..].iter(),
                from.item - items.start,
                content,
            ),
        }
    }

    fn beside<'a>(
        &self,
        mut lines: impl Iterator<Item = &'a Line>,
        column: usize,
        content: &Content,
    ) -> Option<At> {
        let (section, items) = lines.find_map(|line| line.cells(content))?;
        let item = (items.start + column).min(items.end.checked_sub(1)?);
        Some(At { section, item })
    }

    fn ends(&self, content: &Content) -> impl DoubleEndedIterator<Item = At> {
        let lines = self.lines.iter().filter_map(|line| line.cells(content));
        lines.map(|(section, items)| At {
            section,
            item: items.start,
        })
    }
}

#[cfg(test)]
mod tests {
    use serenade_core::{PageId, catalogue::PageLink};
    use serenade_innertube::parse;
    use serenade_testkit::fixture;

    use super::*;
    use crate::{
        router::Route,
        views::page::{
            content::list_kind,
            items::{HEART, LENGTH, MORE, PLAYS},
        },
    };

    const ROOM: Room = Room {
        width: 506.0,
        is_compact: false,
        has_chips: false,
        has_download_state: false,
        about_lines: 0,
        has_more: false,
    };

    fn content(name: &str, id: &str) -> Content {
        let route = Route::from(PageLink {
            id: PageId::parse(id).unwrap(),
            params: None,
        });
        let link = route.link().map(|link| link.id);
        let page = parse::page(&fixture(name), link.as_ref()).unwrap();
        Content::from_page(page, list_kind(&route))
    }

    #[test]
    fn cards_keep_a_good_size_at_every_width() {
        for width in (300..4000).map(|width| width as f32) {
            let card = cell(width, card_columns(width, false), GAP);
            assert!((100.0..=LARGEST_CARD).contains(&card), "{width}: {card}");
        }
    }

    #[test]
    fn titles_of_songs_keep_enough_room() {
        const PADDING: f32 = 16.0;
        const START: f32 = 44.0;
        const GAP_IN_ROW: f32 = 12.0;
        const LEAST_TITLE: f32 = 90.0;
        let room = |width: f32, others: &[f32]| {
            let others = others.iter().map(|other| other + GAP_IN_ROW);
            width - PADDING - others.sum::<f32>()
        };
        for width in (320..4000).map(|width| width as f32) {
            let pick = cell(width, pick_columns(width), PICK_GAP);
            assert!(room(pick, &[START, HEART, MORE]) >= LEAST_TITLE, "{width}");
        }
        let album = content("album", "MPREb_K8qWMWVqXGi");
        for width in (320..620).map(|width| width as f32) {
            let columns = Columns::fitting(&album.sections[0], width, true);
            let mut others = vec![START, HEART, HEART, MORE];
            others.extend(columns.length.then_some(LENGTH));
            others.extend(columns.plays.then_some(PLAYS));
            assert!(room(width, &others) >= LEAST_TITLE, "{width}");
        }
    }

    #[test]
    fn arrow_keys_walk_through_every_part_of_a_page() {
        let artist = content("artist", "UCRr1xG_2WIDs18a6cIiCxeA");
        let plan = Plan::new(&artist, ROOM, &BTreeSet::new());
        let at = |section, item| Some(At { section, item });
        let go = |from: Option<At>, to| plan.moved(from.unwrap(), to, &artist);
        assert_eq!(plan.first(&artist), at(0, 0));
        assert_eq!(go(at(0, 0), Move::Up), None);
        assert_eq!(go(at(0, 0), Move::Right), None);
        assert_eq!(go(at(0, 0), Move::Down), at(0, 1));
        assert_eq!(go(at(0, 3), Move::Down), at(1, 0));
        assert_eq!(go(at(1, 0), Move::Right), at(1, 1));
        assert_eq!(go(at(1, 0), Move::Left), None);
        assert_eq!(go(at(1, 3), Move::Right), None);
        assert_eq!(go(at(1, 2), Move::Down), at(2, 2));
        assert_eq!(go(at(1, 2), Move::Up), at(0, 3));
        assert_eq!(go(at(1, 2), Move::First), at(0, 0));
        assert_eq!(
            go(at(0, 0), Move::Last).unwrap().section,
            artist.sections.len() - 1
        );
    }

    #[test]
    fn a_compact_list_is_half_as_high() {
        let playlist = content("playlist", "VLRDCLAK5uy");
        let height = |is_compact| {
            let plan = Plan::new(&playlist, Room { is_compact, ..ROOM }, &BTreeSet::new());
            let rows = plan.lines.iter().zip(&plan.heights);
            rows.filter(|(line, _)| matches!(line, Line::Row { .. }))
                .map(|(_, height)| height)
                .sum::<f32>()
        };
        assert_eq!(height(true) * 2.0, height(false));
    }

    #[test]
    fn hidden_shelves_leave_no_gap_and_their_absence_is_told() {
        let mut home = content("home", "FEmusic_home");
        home.next = None;
        let titles = home.sections.iter().filter_map(|it| it.title.clone());
        let mut titles: BTreeSet<_> = titles.collect();
        let shown = |hidden: &BTreeSet<String>| {
            let plan = Plan::new(&home, ROOM, hidden);
            let is_title = |line: &&Line| matches!(line, Line::Title(_));
            let count = plan.lines.iter().filter(is_title).count();
            (count, plan.lines.contains(&Line::AllHidden))
        };
        assert_eq!(shown(&titles), (0, true));
        titles.pop_first();
        assert_eq!(shown(&titles), (1, false));
        let plan = Plan::new(&home, ROOM, &titles);
        assert_eq!(
            plan.lines.iter().filter(|it| **it == Line::Space).count(),
            2
        );
    }

    #[test]
    fn a_shelf_of_moods_shows_three_rows_and_its_own_page_all() {
        let mut explore = content("explore", "FEmusic_explore");
        let moods = &mut explore.sections[2];
        let one = moods.items[0].clone();
        moods.items = vec![one; 40];
        let rows = |content: &Content| {
            let plan = Plan::new(content, ROOM, &BTreeSet::new());
            let is_mood = |line: &&Line| matches!(line, Line::Cells { section: 2, .. });
            plan.lines.iter().filter(is_mood).count()
        };
        assert_eq!(rows(&explore), TILE_ROWS_IN_SHELF);
        explore.sections[2].more = None;
        assert_eq!(rows(&explore), 40_usize.div_ceil(tile_columns(ROOM.width)));
    }
}
