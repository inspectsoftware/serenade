use std::{cell::RefCell, error::Error, rc::Rc};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, GraphicalEnvironment, Pixels, QuitMode,
    Render, Task, Window, WindowOptions, WindowingRequest, component::TitleBar, px, size,
};
use serenade_core::{brand, settings::WhenClosed};

use crate::{
    arrangement::{Dialog, Mini, Presence},
    desk::Desk,
    frame::SMALLEST_WINDOW,
    playing::in_words,
    texts,
    theme::Look,
    views::{dialog, mini, shell::Shell, video_frame::close_video_inside},
    window_memory::WindowMemory,
};

type Failure = Box<dyn Error + Send + Sync>;

const FULL_HD_WITHOUT_TASKBAR: [f32; 2] = [1920.0, 1040.0];

/// Decides what the end of a window means, for as long as the app runs.
pub fn watch(cx: &mut App) {
    cx.set_quit_mode(QuitMode::Explicit);
    cx.on_window_closed(|cx, _| {
        if !cx.windows().is_empty() {
            return;
        }
        match Desk::of(cx).arrangement.read(cx).presence {
            Presence::Shown => cx.quit(),
            Presence::Hidden => rest(cx),
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        remember_at_the_end(cx);
        async {}
    })
    .detach();
}

/// Gives back the pictures and the graphics card, which take more memory than the music.
fn rest(cx: &mut App) {
    let covers = Desk::of(cx).covers.clone();
    covers.update(cx, |covers, _| covers.let_go_of_all());
    let resting = cx.request_windowing(WindowingRequest::Headless);
    cx.spawn(async move |_| {
        if let Err(error) = resting.await {
            tracing::warn!(%error, "the graphics card is kept without a window");
        }
    })
    .detach();
}

pub fn open(cx: &mut App) -> Task<Result<(), Failure>> {
    Desk::arrange(cx, |arrangement| arrangement.presence = Presence::Shown);
    let options = options(cx);
    let opening = open_any(options, cx, |window, cx| {
        follow_song(window, cx);
        window.on_window_should_close(cx, may_close);
        #[cfg(feature = "workbench")]
        crate::workbench::tell_when_ready(window);
        cx.new(|cx| Shell::new(window, cx))
    });
    cx.background_spawn(async move { opening.await.map(drop) })
}

/// Names the window after what plays. Windows shows that name above the taskbar.
pub fn follow_song(window: &mut Window, cx: &mut App) {
    let desk = Desk::of(cx);
    let (playing, preferences) = (desk.playing.clone(), desk.preferences.clone());
    let shown = Rc::new(RefCell::new(String::new()));
    let rename = move |window: &mut Window, cx: &App| {
        let title = title(cx);
        if *shown.borrow() != title {
            window.set_window_title(&title);
            shown.replace(title);
        }
    };
    rename(window, cx);
    let look = rename.clone();
    window
        .observe(&playing, cx, move |_, window, cx| look(window, cx))
        .detach();
    window
        .observe(&preferences, cx, move |_, window, cx| rename(window, cx))
        .detach();
}

pub fn title(cx: &App) -> String {
    let desk = Desk::of(cx);
    let song = desk.playing.read(cx).song();
    let song = song.filter(|_| !desk.preferences.read(cx).settings().is_private);
    song.map_or_else(|| brand::NAME.to_owned(), |song| in_words(song))
}

fn options(cx: &App) -> WindowOptions {
    let file = Desk::of(cx).folders.window.as_deref();
    let memory = file.map(WindowMemory::read).unwrap_or_default();
    let screens = cx.displays();
    let screens: Vec<Bounds<Pixels>> = screens
        .iter()
        .map(|screen| screen.visible_bounds())
        .collect();
    let [width, height] = FULL_HD_WITHOUT_TASKBAR.map(px);
    let main = cx.primary_display().map_or_else(
        || Bounds::new(Default::default(), size(width, height)),
        |screen| screen.visible_bounds(),
    );
    WindowOptions {
        window_bounds: Some(memory.bounds(&screens, main)),
        window_min_size: Some(size(px(SMALLEST_WINDOW[0]), px(SMALLEST_WINDOW[1]))),
        focus: !cfg!(feature = "workbench"),
        #[cfg(feature = "workbench")]
        inactive_frame_interval: None,
        app_id: Some(brand::APP_USER_MODEL_ID.to_owned()),
        ..TitleBar::window_options()
    }
}

/// Opens a window, after taking the graphics card back if the app rested.
pub fn open_any<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<Result<AnyWindowHandle, Failure>> {
    let waking = cx
        .graphical_environment()
        .is_none()
        .then(|| cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect())));
    cx.spawn(async move |cx| {
        if let Some(waking) = waking
            && let Err(error) = waking.await
        {
            tracing::warn!(%error, "the graphics card is not taken back");
        }
        let opening = cx.update(|cx| gpui_kit::open_window(options, cx, build));
        let (window, _) = opening.await?;
        Ok(window)
    })
}

pub fn show(cx: &mut App) {
    if matches!(Desk::of(cx).arrangement.read(cx).mini, Mini::Open(_)) {
        return mini::leave(cx);
    }
    bring(cx).detach();
}

/// Brings the main window to the front, and opens it first if there is none. The answer is
/// whether it is there.
pub fn bring(cx: &mut App) -> Task<bool> {
    let arrangement = Desk::of(cx).arrangement.read(cx);
    if let Some(main) = arrangement.main {
        return Task::ready(activate(main, cx));
    }
    let is_being_opened = arrangement.presence == Presence::Shown;
    if is_being_opened {
        return Task::ready(false);
    }
    let opening = open(cx);
    cx.spawn(async move |cx| {
        let Err(error) = opening.await else {
            return cx.update(|cx| {
                let main = Desk::of(cx).arrangement.read(cx).main;
                main.is_some_and(|main| activate(main, cx))
            });
        };
        tracing::error!(%error, "the window cannot open");
        cx.update(|cx| Desk::arrange(cx, |arrangement| arrangement.presence = Presence::Hidden));
        serenade_win::tell(brand::NAME, &texts::window_cannot_open());
        false
    })
}

fn activate(main: AnyWindowHandle, cx: &mut App) -> bool {
    main.update(cx, |_, window, _| window.activate_window())
        .is_ok()
}

/// Closes the window and leaves the app next to the clock.
pub fn hide(window: &mut Window, cx: &mut App) {
    if Desk::of(cx).arrangement.read(cx).presence != Presence::Shown {
        return;
    }
    close_video_inside(cx);
    remember(window, cx);
    Desk::arrange(cx, |arrangement| {
        arrangement.presence = Presence::Hidden;
        arrangement.main = None;
    });
    window.remove_window();
}

pub fn may_close(window: &mut Window, cx: &mut App) -> bool {
    let desk = Desk::of(cx);
    let settings = desk.preferences.read(cx).settings();
    let can_stay = settings.is_set_up && desk.arrangement.read(cx).has_tray;
    match settings.when_closed.filter(|_| can_stay) {
        None if can_stay => {
            dialog::show(Dialog::CloseQuestion, cx);
            false
        }
        Some(WhenClosed::Tray) => {
            hide(window, cx);
            false
        }
        None | Some(WhenClosed::Quit) => {
            remember(window, cx);
            true
        }
    }
}

fn remember(window: &Window, cx: &App) {
    let desk = Desk::of(cx);
    if let Some(file) = &desk.folders.window {
        let arrangement = desk.arrangement.read(cx);
        WindowMemory::of(window, arrangement, Look::of(cx).wishes().hues).write(file);
    }
}

fn remember_at_the_end(cx: &mut App) {
    let desk = Desk::of(cx);
    let arrangement = desk.arrangement.read(cx);
    if let Some(main) = arrangement.main {
        let _ = main.update(cx, |_, window, cx| remember(window, cx));
    } else if let Some(file) = &desk.folders.window {
        WindowMemory::read(file)
            .without_window(arrangement, Look::of(cx).wishes().hues)
            .write(file);
    }
}
