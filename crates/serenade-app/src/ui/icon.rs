use std::borrow::Cow;

use gpui_kit::{
    AssetSource, Result, SharedString, Svg,
    assets::{Assets as KitAssets, icon_assets},
    prelude::*,
    svg,
};

use super::u;

const FILLED: &str = "filled/";
const USUAL_STROKE: &str = "stroke-width=\"2\"";
const THIN_STROKE: &str = "stroke-width=\"1.7\"";

icon_assets!(
    OwnIcons,
    [
        TextAlignJustify,
        ArrowDown,
        ArrowLeft,
        ArrowRight,
        ArrowUp,
        AudioLines,
        Ban,
        Bookmark,
        BookmarkCheck,
        Check,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        CircleAlert,
        CircleArrowDown,
        CircleCheck,
        CircleDashed,
        Clock,
        Compass,
        Disc3,
        Ellipsis,
        ExternalLink,
        EyeOff,
        HatGlasses,
        Heart,
        HeartOff,
        House,
        Info,
        Library,
        Link,
        ListEnd,
        ListMusic,
        ListPlus,
        ListStart,
        LogIn,
        Maximize2,
        MicVocal,
        Minus,
        MonitorPlay,
        Moon,
        Music,
        Pause,
        Pencil,
        PictureInPicture2,
        Pin,
        PinOff,
        Play,
        Plus,
        Radio,
        RefreshCw,
        Repeat,
        Repeat1,
        Search,
        Settings,
        Shuffle,
        SkipBack,
        SkipForward,
        SlidersHorizontal,
        ThumbsDown,
        Trash,
        Undo2,
        User,
        UserRound,
        UserRoundCheck,
        UserRoundPlus,
        Volume,
        Volume1,
        Volume2,
        VolumeX,
        X
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Account,
    Album,
    Artist,
    Back,
    Ban,
    Check,
    Clear,
    Close,
    Compact,
    Descending,
    Dislike,
    Down,
    Download,
    Downloaded,
    Edit,
    Explore,
    Fill,
    Follow,
    Followed,
    Forward,
    Hide,
    Home,
    Info,
    Later,
    Left,
    Library,
    Like,
    Liked,
    Link,
    Loud,
    Lyrics,
    Middle,
    Mini,
    Minus,
    More,
    Muted,
    Next,
    Note,
    Open,
    Past,
    Pause,
    Pin,
    Play,
    PlayNext,
    Playing,
    Playlist,
    Plus,
    Previous,
    Private,
    Problem,
    Queue,
    Quiet,
    Radio,
    Repeat,
    RepeatOne,
    Right,
    Save,
    Saved,
    Search,
    Settings,
    Shuffle,
    SignIn,
    Sleep,
    Sound,
    Undo,
    Unlike,
    Unpin,
    Up,
    Update,
    Video,
    Waiting,
}

impl Icon {
    pub fn for_kit(self) -> gpui_kit::component::Icon {
        gpui_kit::component::Icon::empty().path(self.path())
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::Account => "icons/user-round.svg",
            Self::Album => "icons/disc-3.svg",
            Self::Artist => "icons/user.svg",
            Self::Back => "icons/arrow-left.svg",
            Self::Ban => "icons/ban.svg",
            Self::Check => "icons/check.svg",
            Self::Clear => "icons/trash.svg",
            Self::Close => "icons/x.svg",
            Self::Compact => "icons/text-align-justify.svg",
            Self::Descending => "icons/arrow-down.svg",
            Self::Dislike => "icons/thumbs-down.svg",
            Self::Down => "icons/chevron-down.svg",
            Self::Download => "icons/circle-arrow-down.svg",
            Self::Downloaded => "icons/circle-check.svg",
            Self::Edit => "icons/pencil.svg",
            Self::Explore => "icons/compass.svg",
            Self::Fill => "icons/maximize-2.svg",
            Self::Follow => "icons/user-round-plus.svg",
            Self::Followed => "icons/user-round-check.svg",
            Self::Forward => "icons/arrow-right.svg",
            Self::Hide => "icons/eye-off.svg",
            Self::Home => "icons/house.svg",
            Self::Info => "icons/info.svg",
            Self::Later => "icons/list-end.svg",
            Self::Left => "icons/chevron-left.svg",
            Self::Library => "icons/library.svg",
            Self::Like => "icons/heart.svg",
            Self::Liked => "filled/heart.svg",
            Self::Link => "icons/link.svg",
            Self::Loud => "icons/volume-2.svg",
            Self::Lyrics => "icons/mic-vocal.svg",
            Self::Middle => "icons/volume-1.svg",
            Self::Mini => "icons/picture-in-picture-2.svg",
            Self::Minus => "icons/minus.svg",
            Self::More => "icons/ellipsis.svg",
            Self::Muted => "icons/volume-x.svg",
            Self::Next => "filled/skip-forward.svg",
            Self::Note => "icons/music.svg",
            Self::Open => "icons/external-link.svg",
            Self::Past => "icons/clock.svg",
            Self::Pause => "filled/pause.svg",
            Self::Pin => "icons/pin.svg",
            Self::Play => "filled/play.svg",
            Self::PlayNext => "icons/list-start.svg",
            Self::Playing => "icons/audio-lines.svg",
            Self::Playlist => "icons/list-plus.svg",
            Self::Plus => "icons/plus.svg",
            Self::Previous => "filled/skip-back.svg",
            Self::Private => "icons/hat-glasses.svg",
            Self::Problem => "icons/circle-alert.svg",
            Self::Queue => "icons/list-music.svg",
            Self::Quiet => "icons/volume.svg",
            Self::Radio => "icons/radio.svg",
            Self::Repeat => "icons/repeat.svg",
            Self::RepeatOne => "icons/repeat-1.svg",
            Self::Right => "icons/chevron-right.svg",
            Self::Save => "icons/bookmark.svg",
            Self::Saved => "icons/bookmark-check.svg",
            Self::Search => "icons/search.svg",
            Self::Settings => "icons/settings.svg",
            Self::Shuffle => "icons/shuffle.svg",
            Self::SignIn => "icons/log-in.svg",
            Self::Sleep => "icons/moon.svg",
            Self::Sound => "icons/sliders-horizontal.svg",
            Self::Undo => "icons/undo-2.svg",
            Self::Unlike => "icons/heart-off.svg",
            Self::Unpin => "icons/pin-off.svg",
            Self::Up => "icons/arrow-up.svg",
            Self::Update => "icons/refresh-cw.svg",
            Self::Video => "icons/monitor-play.svg",
            Self::Waiting => "icons/circle-dashed.svg",
        }
    }
}

pub fn icon(icon: Icon, size: f32) -> Svg {
    svg().path(icon.path()).size(u(size)).flex_none()
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let (name, is_filled) = match path.strip_prefix(FILLED) {
            Some(name) => (format!("icons/{name}"), true),
            None => (path.to_owned(), false),
        };
        let picture = match OwnIcons.load(&name)? {
            Some(picture) => Some(picture),
            None => KitAssets.load(&name)?,
        };
        let Some(picture) = picture else {
            return Ok(None);
        };
        let thin = String::from_utf8_lossy(&picture).replace(USUAL_STROKE, THIN_STROKE);
        let drawn = if is_filled {
            thin.replace("fill=\"none\"", "fill=\"currentColor\"")
        } else {
            thin
        };
        Ok(Some(drawn.into_bytes().into()))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        KitAssets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 69] = [
        Icon::Account,
        Icon::Album,
        Icon::Artist,
        Icon::Back,
        Icon::Check,
        Icon::Clear,
        Icon::Close,
        Icon::Compact,
        Icon::Descending,
        Icon::Dislike,
        Icon::Down,
        Icon::Download,
        Icon::Downloaded,
        Icon::Edit,
        Icon::Explore,
        Icon::Fill,
        Icon::Follow,
        Icon::Followed,
        Icon::Forward,
        Icon::Home,
        Icon::Info,
        Icon::Later,
        Icon::Left,
        Icon::Library,
        Icon::Like,
        Icon::Liked,
        Icon::Link,
        Icon::Loud,
        Icon::Lyrics,
        Icon::Middle,
        Icon::Mini,
        Icon::Minus,
        Icon::More,
        Icon::Muted,
        Icon::Next,
        Icon::Note,
        Icon::Open,
        Icon::Past,
        Icon::Pause,
        Icon::Pin,
        Icon::Play,
        Icon::PlayNext,
        Icon::Playing,
        Icon::Playlist,
        Icon::Plus,
        Icon::Previous,
        Icon::Private,
        Icon::Problem,
        Icon::Queue,
        Icon::Quiet,
        Icon::Radio,
        Icon::Repeat,
        Icon::RepeatOne,
        Icon::Right,
        Icon::Save,
        Icon::Saved,
        Icon::Search,
        Icon::Settings,
        Icon::Shuffle,
        Icon::SignIn,
        Icon::Sleep,
        Icon::Sound,
        Icon::Undo,
        Icon::Unlike,
        Icon::Unpin,
        Icon::Up,
        Icon::Update,
        Icon::Video,
        Icon::Waiting,
    ];

    #[test]
    fn every_icon_is_drawn_with_a_thin_line() {
        for icon in ALL {
            let picture = Assets.load(icon.path()).unwrap().unwrap();
            let picture = String::from_utf8(picture.into_owned()).unwrap();
            assert!(picture.contains(THIN_STROKE), "{icon:?}");
            let is_filled = icon.path().starts_with(FILLED);
            assert_eq!(picture.contains("fill=\"none\""), !is_filled, "{icon:?}");
        }
    }
}
