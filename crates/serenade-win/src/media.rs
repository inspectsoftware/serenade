use std::time::Duration;

use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    },
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    Win32::System::WinRT::ISystemMediaTransportControlsInterop,
    core::{HSTRING, Result, factory},
};

use crate::window::UnseenWindow;

/// Shows what plays in Windows' media flyout and on the lock screen, and hears media keys.
pub struct MediaControls {
    controls: SystemMediaTransportControls,
    _window: UnseenWindow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaButton {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    SeekTo(Duration),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaState {
    #[default]
    Closed,
    Playing,
    Paused,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaTexts {
    pub title: String,
    pub artist: String,
    pub album: String,
}

impl MediaControls {
    /// Call this on a thread that handles the messages of its windows.
    pub fn new(hear: impl Fn(MediaButton) + Send + Sync + Clone + 'static) -> Result<Self> {
        let window = UnseenWindow::new()?;
        let interop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls =
            unsafe { interop.GetForWindow(window.handle())? };
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        controls.SetIsEnabled(false)?;
        let hear_seek = hear.clone();
        controls.ButtonPressed(&TypedEventHandler::new(
            move |_,
                  pressed: windows::core::Ref<
                '_,
                SystemMediaTransportControlsButtonPressedEventArgs,
            >| {
                if let Some(button) = named(pressed.ok()?.Button()?) {
                    hear(button);
                }
                Ok(())
            },
        ))?;
        controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
            move |_, asked: windows::core::Ref<'_, PlaybackPositionChangeRequestedEventArgs>| {
                let to = asked.ok()?.RequestedPlaybackPosition()?;
                let to = to.Duration.max(0).unsigned_abs() * 100;
                hear_seek(MediaButton::SeekTo(Duration::from_nanos(to)));
                Ok(())
            },
        ))?;
        Ok(Self {
            controls,
            _window: window,
        })
    }

    /// Shows a song, with its cover as a JPEG or PNG file.
    pub fn show(&self, texts: &MediaTexts, cover: Option<&[u8]>) -> Result<()> {
        let shown = self.controls.DisplayUpdater()?;
        shown.ClearAll()?;
        shown.SetType(MediaPlaybackType::Music)?;
        let music = shown.MusicProperties()?;
        music.SetTitle(&HSTRING::from(&texts.title))?;
        music.SetArtist(&HSTRING::from(&texts.artist))?;
        music.SetAlbumTitle(&HSTRING::from(&texts.album))?;
        if let Some(cover) = cover {
            shown.SetThumbnail(&stream_of(cover)?)?;
        }
        shown.Update()
    }

    pub fn set_state(&self, state: MediaState) -> Result<()> {
        self.controls.SetIsEnabled(state != MediaState::Closed)?;
        self.controls.SetPlaybackStatus(match state {
            MediaState::Closed => MediaPlaybackStatus::Closed,
            MediaState::Playing => MediaPlaybackStatus::Playing,
            MediaState::Paused => MediaPlaybackStatus::Paused,
        })
    }

    pub fn set_place(&self, at: Duration, length: Duration) -> Result<()> {
        let place = SystemMediaTransportControlsTimelineProperties::new()?;
        let start = TimeSpan::default();
        place.SetStartTime(start)?;
        place.SetMinSeekTime(start)?;
        place.SetEndTime(length.into())?;
        place.SetMaxSeekTime(length.into())?;
        place.SetPosition(at.min(length).into())?;
        self.controls.UpdateTimelineProperties(&place)
    }
}

fn named(button: Button) -> Option<MediaButton> {
    Some(match button {
        Button::Play => MediaButton::Play,
        Button::Pause => MediaButton::Pause,
        Button::Stop => MediaButton::Stop,
        Button::Next => MediaButton::Next,
        Button::Previous => MediaButton::Previous,
        _ => return None,
    })
}

fn stream_of(file: &[u8]) -> Result<RandomAccessStreamReference> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(file)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}
