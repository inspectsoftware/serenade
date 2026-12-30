use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    PageId, PlaylistId, VideoId,
    account::{Marks, Tie},
    names,
};

const LENGTHS_DIFFER_BY: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PageLink {
    pub id: PageId,
    pub params: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub page: Option<PageId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover(Url);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SongKind {
    Song,
    Video,
    Episode,
    Upload,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    pub id: VideoId,
    pub title: String,
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    pub duration: Option<Duration>,
    pub cover: Option<Cover>,
    pub kind: SongKind,
    pub explicit: bool,
    pub playable: bool,
    pub note: Option<String>,
    pub counterpart: Option<VideoId>,
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CollectionKind {
    Album,
    Artist,
    Playlist,
    Podcast,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub kind: CollectionKind,
    pub link: PageLink,
    pub title: String,
    pub note: Option<String>,
    pub cover: Option<Cover>,
    pub explicit: bool,
    pub plays: Option<PlaylistId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tie: Option<Tie>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub title: String,
    pub link: PageLink,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Song(Song),
    Collection(Collection),
    Category(Category),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: Option<String>,
    pub more: Option<PageLink>,
    pub items: Vec<Item>,
    pub next: Option<Continuation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub title: String,
    pub by: Vec<Named>,
    pub notes: Vec<String>,
    pub description: Option<String>,
    pub cover: Option<Cover>,
    pub explicit: bool,
    pub plays: Option<PlaylistId>,
    pub radio: Option<PlaylistId>,
    #[serde(default)]
    pub tie: Option<Tie>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub header: Option<Header>,
    pub chips: Vec<Category>,
    pub countries: Vec<String>,
    pub shelves: Vec<Shelf>,
    pub next: Option<Continuation>,
    pub skipped: Vec<String>,
}

/// All songs of an album or a playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub about: Collection,
    pub songs: Vec<Song>,
    /// How many more songs YouTube counts than it shows. Nothing if some may have been left out.
    pub hidden: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub corrected: Option<String>,
    pub best: Option<Item>,
    pub shelves: Vec<Shelf>,
    pub next: Option<Continuation>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestions {
    pub texts: Vec<String>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpNext {
    pub songs: Vec<Song>,
    pub current: usize,
    pub next: Option<Continuation>,
    pub lyrics: Option<PageId>,
    pub related: Option<PageId>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continuation(pub String);

const SMALL_STILL: u32 = 180;

impl Song {
    /// Whether one is the other, or its music video.
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.id == other.id
            || self.counterpart.as_ref() == Some(&other.id)
            || other.counterpart.as_ref() == Some(&self.id)
    }

    /// Whether this can be heard in the place of a music video of the same song.
    pub fn can_stand_for(&self, video: &Self) -> bool {
        let is_as_long = self
            .lengths_apart(video)
            .is_none_or(|apart| apart <= LENGTHS_DIFFER_BY);
        self.kind == SongKind::Song && self.playable && is_as_long
    }

    fn lengths_apart(&self, other: &Self) -> Option<Duration> {
        Some(self.duration?.abs_diff(other.duration?))
    }
}

impl Found {
    fn songs(&self) -> impl Iterator<Item = &Song> {
        let items = self.shelves.iter().flat_map(|shelf| &shelf.items);
        self.best.iter().chain(items).filter_map(|item| match item {
            Item::Song(song) => Some(song),
            _ => None,
        })
    }

    /// The music video of this song: by its artist and no other version, with the same name, or
    /// else with a similar name and about as long.
    pub fn video_of<'a>(&'a self, song: &'a Song) -> Option<&'a Song> {
        let artist = &song.artists.first()?.name;
        let title = names::title(&song.title, artist);
        let videos = || {
            let videos = self.by(artist, SongKind::Video);
            videos.filter(|(_, video)| !names::remakes(&video.title, &song.title, artist))
        };
        let is_as_long = |video: &Song| {
            let apart = song.lengths_apart(video);
            apart.is_some_and(|apart| apart <= LENGTHS_DIFFER_BY)
        };
        let same = videos().find(|(name, _)| names::are_same(name, &title));
        let similar =
            || videos().find(|(name, video)| names::are_alike(name, &title) && is_as_long(video));
        same.or_else(similar).map(|(_, video)| video)
    }

    /// The song of this music video as it is on an album: by the same artist, with the same
    /// name, and about as long.
    pub fn album_version_of<'a>(&'a self, video: &'a Song) -> Option<&'a Song> {
        let artist = &video.artists.first()?.name;
        let title = names::title(&video.title, artist);
        self.by(artist, SongKind::Song)
            .filter(|(name, _)| names::are_same(name, &title))
            .map(|(_, song)| song)
            .filter(|song| song.can_stand_for(video))
            .min_by_key(|song| song.lengths_apart(video))
    }

    fn by<'a>(
        &'a self,
        artist: &'a str,
        kind: SongKind,
    ) -> impl Iterator<Item = (String, &'a Song)> {
        let songs = self.songs().filter(move |song| {
            let mut artists = song.artists.iter();
            song.kind == kind && artists.any(|by| names::are_same_artist(&by.name, artist))
        });
        songs.map(move |song| (names::title(&song.title, artist), song))
    }
}

impl Header {
    pub fn as_collection(&self, page: &PageLink) -> Collection {
        let id = page.id.as_str();
        let kind = match &self.tie {
            Some(Tie::Following { .. }) => CollectionKind::Artist,
            _ if page.id.is_artist() => CollectionKind::Artist,
            _ if page.id.is_album() => CollectionKind::Album,
            _ if id.starts_with("MPSP") => CollectionKind::Podcast,
            _ => CollectionKind::Playlist,
        };
        Collection {
            kind,
            link: page.clone(),
            title: self.title.clone(),
            note: None,
            cover: self.cover.clone(),
            explicit: self.explicit,
            plays: self.plays.clone(),
            tie: self.tie.clone(),
        }
    }
}

impl Cover {
    pub fn new(url: Url) -> Self {
        Self(url)
    }

    pub fn sized(&self, pixels: u32) -> Url {
        if pixels <= SMALL_STILL
            && let Some(small) = self.still("mqdefault.jpg")
        {
            return small;
        }
        self.resized(&format!("w{pixels}-h{pixels}-l90-rj"))
    }

    /// Cut to a square around what matters in the picture.
    pub fn square(&self, pixels: u32) -> Url {
        self.resized(&format!("w{pixels}-h{pixels}-p-l90-rj"))
    }

    pub fn always_there(&self) -> Option<Url> {
        self.still("hqdefault.jpg")
    }

    fn resized(&self, wanted: &str) -> Url {
        let mut url = self.0.clone();
        if let Some((picture, options)) = self.0.path().rsplit_once('=')
            && options.starts_with(['w', 's'])
        {
            url.set_path(&format!("{picture}={wanted}"));
        }
        url
    }

    fn still(&self, name: &str) -> Option<Url> {
        if self.0.host_str() != Some("i.ytimg.com") {
            return None;
        }
        let (folder, _) = self.0.path().rsplit_once('/')?;
        let mut url = self.0.clone();
        url.set_path(&format!("{folder}/{name}"));
        url.set_query(None);
        Some(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(url: &str) -> String {
        Cover::new(url.parse().unwrap()).sized(544).into()
    }

    #[test]
    fn wide_pictures_are_cut_to_a_square() {
        let wide = "https://lh3.googleusercontent.com/abc=w540-h225-p-l90-rj";
        assert_eq!(
            Cover::new(wide.parse().unwrap()).square(256).as_str(),
            "https://lh3.googleusercontent.com/abc=w256-h256-p-l90-rj"
        );
    }

    #[test]
    fn google_covers_come_in_any_size() {
        let wanted = "https://lh3.googleusercontent.com/abc-DEF=w544-h544-l90-rj";
        assert_eq!(
            sized("https://lh3.googleusercontent.com/abc-DEF=w60-h60-l90-rj"),
            wanted
        );
        assert_eq!(
            sized("https://lh3.googleusercontent.com/abc-DEF=s192"),
            wanted
        );
    }

    #[test]
    fn video_pictures_keep_their_address() {
        let url = "https://i.ytimg.com/vi/gAjR4_CbPpQ/hqdefault.jpg?sqp=a%3D%3D&rs=b";
        assert_eq!(sized(url), url);
    }

    fn song(id: &str, kind: SongKind, title: &str, artist: &str, seconds: u64) -> Song {
        Song {
            id: VideoId::parse(id).unwrap(),
            title: title.to_owned(),
            artists: vec![Named {
                name: artist.to_owned(),
                page: None,
            }],
            album: None,
            duration: (seconds > 0).then(|| Duration::from_secs(seconds)),
            cover: None,
            kind,
            explicit: false,
            playable: true,
            note: None,
            counterpart: None,
            marks: Marks::default(),
        }
    }

    fn found(songs: Vec<Song>) -> Found {
        let shelf = Shelf {
            title: None,
            more: None,
            items: songs.into_iter().map(Item::Song).collect(),
            next: None,
        };
        Found {
            corrected: None,
            best: None,
            shelves: vec![shelf],
            next: None,
            skipped: Vec::new(),
        }
    }

    #[test]
    fn a_video_finds_the_album_version_with_the_nearest_length() {
        let video = |title, seconds| song("vvvvvvvvvvv", SongKind::Video, title, "Band", seconds);
        let found = found(vec![
            song("aaaaaaaaaaa", SongKind::Song, "Song (Live)", "Band", 200),
            song("bbbbbbbbbbb", SongKind::Song, "Song", "Another Band", 200),
            song("ccccccccccc", SongKind::Video, "Song", "Band", 200),
            song("ddddddddddd", SongKind::Song, "Song", "BAND", 185),
            song("eeeeeeeeeee", SongKind::Song, "Song (feat. X)", "Band", 196),
        ]);
        let version = |video: Song| {
            let version = found.album_version_of(&video);
            version.map(|song| song.id.as_str().chars().next().unwrap())
        };
        assert_eq!(
            version(video("Band - Song (Official Video)", 200)),
            Some('e')
        );
        assert_eq!(version(video("Song", 170)), Some('d'));
        assert_eq!(version(video("Song", 0)), Some('d'));
        assert_eq!(version(video("Song (Live)", 201)), Some('a'));
        assert_eq!(version(video("Song", 240)), None);
        assert_eq!(version(video("Song in the Rain", 200)), None);
    }

    fn chosen_video(wanted: &Song, videos: Vec<Song>) -> Option<char> {
        let found = found(videos);
        let video = found.video_of(wanted)?;
        video.id.as_str().chars().next()
    }

    #[test]
    fn a_song_finds_its_video_by_its_name_first() {
        let wanted = song("sssssssssss", SongKind::Song, "Song", "Band", 200);
        let video = |id, title, seconds| song(id, SongKind::Video, title, "Band", seconds);
        let longer_name = video("aaaaaaaaaaa", "「Song」 Song in the Rain", 205);
        let much_shorter = video("bbbbbbbbbbb", "Band - Song [Official Video]", 120);
        let choose = |videos| chosen_video(&wanted, videos);
        assert_eq!(choose(vec![longer_name.clone(), much_shorter]), Some('b'));
        assert_eq!(choose(vec![longer_name]), Some('a'));
        assert_eq!(choose(vec![wanted.clone()]), None);
        for seconds in [0, 150] {
            let another = video("ccccccccccc", "Song in the Rain", seconds);
            assert_eq!(choose(vec![another]), None, "{seconds}");
        }
        let by_label = song("ddddddddddd", SongKind::Video, "Song", "BandVEVO", 200);
        assert_eq!(choose(vec![by_label]), Some('d'));
    }

    #[test]
    fn other_versions_are_not_the_video_of_a_song() {
        let band = "Three Days Grace";
        let title = "Animal I Have Become";
        let wanted = song("sssssssssss", SongKind::Song, title, band, 231);
        let nightcore = "「Nightcore」 Animal I Have Become - Three Days Grace ♡ (Lyrics)";
        for seconds in [206, 231] {
            let nightcore = song("nnnnnnnnnnn", SongKind::Video, nightcore, band, seconds);
            assert_eq!(chosen_video(&wanted, vec![nightcore]), None);
        }
        let live = song("sssssssssss", SongKind::Song, "Song (Live)", "Band", 200);
        let title = "Band - Song (Live) [Official Video]";
        let video = song("lllllllllll", SongKind::Video, title, "Band", 0);
        assert_eq!(chosen_video(&live, vec![video]), Some('l'));
    }

    #[test]
    fn a_video_named_in_two_scripts_is_found() {
        let wanted = song("sssssssssss", SongKind::Song, "Usseewa", "Ado", 204);
        let title = "【Ado】うっせぇわ (Usseewa)";
        let video = song("aaaaaaaaaaa", SongKind::Video, title, "Ado", 208);
        assert_eq!(chosen_video(&wanted, vec![video]), Some('a'));
    }

    #[test]
    fn small_video_pictures_need_little_data() {
        let cover = Cover::new("https://i.ytimg.com/vi/a/hq720.jpg?sqp=b".parse().unwrap());
        let small = cover.sized(128);
        assert_eq!(small.as_str(), "https://i.ytimg.com/vi/a/mqdefault.jpg");
        let spare = cover.always_there().unwrap();
        assert_eq!(spare.as_str(), "https://i.ytimg.com/vi/a/hqdefault.jpg");
    }
}
