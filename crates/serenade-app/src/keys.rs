use gpui_kit::{App, KeyBinding, actions};

pub const APP: &str = "Serenade";
pub const SEARCH_BOX: &str = "SearchBox";
pub const QUEUE: &str = "Queue";
pub const PAGE: &str = "Page";

const EVERYWHERE: Option<&str> = Some(APP);
const NOT_WHILE_TYPING: Option<&str> = Some("Serenade && !Input");
const IN_SEARCH: Option<&str> = Some("SearchBox > Input");
const IN_QUEUE: Option<&str> = Some(QUEUE);
const IN_PAGE: Option<&str> = Some(PAGE);

actions!(
    serenade,
    [
        TogglePlay,
        NextSong,
        PreviousSong,
        SeekBack,
        SeekForward,
        Louder,
        Quieter,
        Mute,
        ToggleLike,
        FindMusic,
        ToggleQueue,
        ToggleLyrics,
        ToggleSound,
        ToggleNowPlaying,
        ToggleMini,
        GoBack,
        GoForward,
        OpenSettings,
        LargerInterface,
        SmallerInterface,
        UsualInterface,
        CloseTop,
        ChooseNext,
        ChoosePrevious,
        LeaveSearch,
        MoveUp,
        MoveDown,
        RemoveSong,
        Quit,
    ]
);

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("space", TogglePlay, NOT_WHILE_TYPING),
        KeyBinding::new("ctrl-right", NextSong, NOT_WHILE_TYPING),
        KeyBinding::new("ctrl-left", PreviousSong, NOT_WHILE_TYPING),
        KeyBinding::new("shift-left", SeekBack, NOT_WHILE_TYPING),
        KeyBinding::new("shift-right", SeekForward, NOT_WHILE_TYPING),
        KeyBinding::new("ctrl-up", Louder, EVERYWHERE),
        KeyBinding::new("ctrl-down", Quieter, EVERYWHERE),
        KeyBinding::new("m", Mute, NOT_WHILE_TYPING),
        KeyBinding::new("l", ToggleLike, NOT_WHILE_TYPING),
        KeyBinding::new("q", ToggleQueue, NOT_WHILE_TYPING),
        KeyBinding::new("y", ToggleLyrics, NOT_WHILE_TYPING),
        KeyBinding::new("e", ToggleSound, NOT_WHILE_TYPING),
        KeyBinding::new("f", ToggleNowPlaying, NOT_WHILE_TYPING),
        KeyBinding::new("ctrl-m", ToggleMini, EVERYWHERE),
        KeyBinding::new("ctrl-k", FindMusic, EVERYWHERE),
        KeyBinding::new("ctrl-f", FindMusic, EVERYWHERE),
        KeyBinding::new("ctrl-k", FindMusic, IN_SEARCH),
        KeyBinding::new("ctrl-f", FindMusic, IN_SEARCH),
        KeyBinding::new("alt-left", GoBack, EVERYWHERE),
        KeyBinding::new("alt-right", GoForward, EVERYWHERE),
        KeyBinding::new("ctrl-,", OpenSettings, EVERYWHERE),
        KeyBinding::new("ctrl-=", LargerInterface, EVERYWHERE),
        KeyBinding::new("ctrl-+", LargerInterface, EVERYWHERE),
        KeyBinding::new("ctrl--", SmallerInterface, EVERYWHERE),
        KeyBinding::new("ctrl-0", UsualInterface, EVERYWHERE),
        KeyBinding::new("escape", CloseTop, EVERYWHERE),
        KeyBinding::new("down", ChooseNext, IN_SEARCH),
        KeyBinding::new("up", ChoosePrevious, IN_SEARCH),
        KeyBinding::new("escape", LeaveSearch, IN_SEARCH),
        KeyBinding::new("alt-up", MoveUp, IN_QUEUE),
        KeyBinding::new("alt-down", MoveDown, IN_QUEUE),
        KeyBinding::new("delete", RemoveSong, IN_QUEUE),
        KeyBinding::new("alt-up", MoveUp, IN_PAGE),
        KeyBinding::new("alt-down", MoveDown, IN_PAGE),
        KeyBinding::new("delete", RemoveSong, IN_PAGE),
    ]);
}
