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
        ChartNoAxesColumn,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        CircleAlert,
        Clock,
        Compass,
        Disc3,
        Ellipsis,
        ExternalLink,
        FaceSlightlySmiling,
        House,
        Info,
        Link,
        ListEnd,
        ListMusic,
        ListStart,
        Maximize2,
        MicVocal,
        Minus,
        MonitorPlay,
        Music,
        Pause,
        PictureInPicture2,
        Pin,
        PinOff,
        Play,
        Plus,
        Radio,
        Repeat,
        Repeat1,
        Search,
        Settings,
        Shuffle,
        SkipBack,
        SkipForward,
        Trash,
        Undo2,
        User,
        Volume,
        Volume1,
        Volume2,
        VolumeX,
        X
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Album,
    Artist,
    Back,
    Charts,
    Clear,
    Close,
    Compact,
    Descending,
    Down,
    Explore,
    Fill,
    Forward,
    Home,
    Info,
    Later,
    Left,
    Link,
    Loud,
    Lyrics,
    Middle,
    Mini,
    Minus,
    Moods,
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
    Plus,
    Previous,
    Problem,
    Queue,
    Quiet,
    Radio,
    Repeat,
    RepeatOne,
    Right,
    Search,
    Settings,
    Shuffle,
    Undo,
    Unpin,
    Up,
    Video,
}

impl Icon {
    pub fn for_kit(self) -> gpui_kit::component::Icon {
        gpui_kit::component::Icon::empty().path(self.path())
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::Album => "icons/disc-3.svg",
            Self::Artist => "icons/user.svg",
            Self::Back => "icons/arrow-left.svg",
            Self::Charts => "icons/chart-no-axes-column.svg",
            Self::Clear => "icons/trash.svg",
            Self::Close => "icons/x.svg",
            Self::Compact => "icons/text-align-justify.svg",
            Self::Descending => "icons/arrow-down.svg",
            Self::Down => "icons/chevron-down.svg",
            Self::Explore => "icons/compass.svg",
            Self::Fill => "icons/maximize-2.svg",
            Self::Forward => "icons/arrow-right.svg",
            Self::Home => "icons/house.svg",
            Self::Info => "icons/info.svg",
            Self::Later => "icons/list-end.svg",
            Self::Left => "icons/chevron-left.svg",
            Self::Link => "icons/link.svg",
            Self::Loud => "icons/volume-2.svg",
            Self::Lyrics => "icons/mic-vocal.svg",
            Self::Middle => "icons/volume-1.svg",
            Self::Mini => "icons/picture-in-picture-2.svg",
            Self::Minus => "icons/minus.svg",
            Self::Moods => "icons/face-slightly-smiling.svg",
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
            Self::Plus => "icons/plus.svg",
            Self::Previous => "filled/skip-back.svg",
            Self::Problem => "icons/circle-alert.svg",
            Self::Queue => "icons/list-music.svg",
            Self::Quiet => "icons/volume.svg",
            Self::Radio => "icons/radio.svg",
            Self::Repeat => "icons/repeat.svg",
            Self::RepeatOne => "icons/repeat-1.svg",
            Self::Right => "icons/chevron-right.svg",
            Self::Search => "icons/search.svg",
            Self::Settings => "icons/settings.svg",
            Self::Shuffle => "icons/shuffle.svg",
            Self::Undo => "icons/undo-2.svg",
            Self::Unpin => "icons/pin-off.svg",
            Self::Up => "icons/arrow-up.svg",
            Self::Video => "icons/monitor-play.svg",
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

    const ALL: [Icon; 50] = [
        Icon::Album,
        Icon::Artist,
        Icon::Back,
        Icon::Charts,
        Icon::Clear,
        Icon::Close,
        Icon::Compact,
        Icon::Descending,
        Icon::Down,
        Icon::Explore,
        Icon::Fill,
        Icon::Forward,
        Icon::Home,
        Icon::Info,
        Icon::Later,
        Icon::Left,
        Icon::Link,
        Icon::Loud,
        Icon::Lyrics,
        Icon::Middle,
        Icon::Mini,
        Icon::Minus,
        Icon::Moods,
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
        Icon::Plus,
        Icon::Previous,
        Icon::Problem,
        Icon::Queue,
        Icon::Quiet,
        Icon::Radio,
        Icon::Repeat,
        Icon::RepeatOne,
        Icon::Right,
        Icon::Search,
        Icon::Settings,
        Icon::Shuffle,
        Icon::Undo,
        Icon::Unpin,
        Icon::Up,
        Icon::Video,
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
