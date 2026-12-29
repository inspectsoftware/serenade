use gpui_kit::App;
use serenade_win::{Taskbar, TaskbarButtons, TaskbarProgress, WindowId};
use tokio::sync::{mpsc::UnboundedSender, watch};

use super::Request;
use crate::{desk::Desk, texts};

const STEPS: f32 = 200.0;

/// The buttons in the preview above the taskbar, and the progress on the taskbar button.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskbarShown {
    pub buttons: TaskbarButtons,
    pub progress: TaskbarProgress,
}

impl TaskbarShown {
    pub fn of(cx: &App) -> Self {
        let desk = Desk::of(cx);
        let playing = desk.playing.read(cx);
        let is_playing = playing.is_playing();
        let toggle = if is_playing {
            texts::pause()
        } else {
            texts::play()
        };
        let part = playing.now().duration.map(|length| {
            let at = playing.position.read(cx).at;
            let part = at.div_duration_f32(length.max(at));
            (part * STEPS).round() / STEPS
        });
        let has_progress = desk.preferences.read(cx).settings().taskbar_progress;
        let part = part.filter(|part| has_progress && part.is_finite());
        Self {
            buttons: TaskbarButtons {
                previous: texts::previous().to_string(),
                toggle: toggle.to_string(),
                next: texts::next().to_string(),
                is_playing,
                can_press: playing.song().is_some(),
            },
            progress: match part {
                None => TaskbarProgress::Hidden,
                Some(part) if is_playing => TaskbarProgress::Playing(part),
                Some(part) => TaskbarProgress::Paused(part),
            },
        }
    }
}

pub async fn keep(
    window: WindowId,
    mut shown: watch::Receiver<TaskbarShown>,
    tell: UnboundedSender<Request>,
) {
    let mut before = shown.borrow_and_update().clone();
    let hear = move |button| drop(tell.send(Request::from(button)));
    let taskbar = match Taskbar::new(window, before.buttons.clone(), hear) {
        Ok(taskbar) => taskbar,
        Err(error) => {
            tracing::warn!(%error, "the taskbar takes no buttons");
            return;
        }
    };
    taskbar.show_progress(before.progress);
    while shown.changed().await.is_ok() {
        let now = shown.borrow_and_update().clone();
        if before.buttons != now.buttons {
            taskbar.show_buttons(now.buttons.clone());
        }
        if before.progress != now.progress {
            taskbar.show_progress(now.progress);
        }
        before = now;
    }
}
