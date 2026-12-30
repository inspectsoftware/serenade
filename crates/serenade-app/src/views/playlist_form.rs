use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FocusHandle, FontWeight, Pixels,
    Point, Render, Role, SharedString, TestSupportExt, Window,
    component::input::{Input, InputEvent, InputState, Textarea, TextareaState},
    div,
    prelude::*,
};
use serenade_core::{
    PlaylistId, VideoId,
    account::{Tie, Visibility},
    catalogue::{Header, Song},
};
use serenade_innertube::{NewPlaylist, PlaylistEdit};

use crate::{
    catalogue::Trouble,
    desk::Desk,
    household,
    playing::describe,
    texts,
    theme::Look,
    ui::{Button, EdgeExt, Space, SpokenExt, TextSize, chip, heading, u},
};

const WIDTH: f32 = 420.0;

/// Name, description and audience of a new playlist or of one's own.
pub struct PlaylistForm {
    purpose: Purpose,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    visibility: Option<Visibility>,
    trouble: Option<SharedString>,
    is_busy: bool,
    focus_before: Option<FocusHandle>,
}

enum Purpose {
    Create { songs: Vec<VideoId> },
    Edit { list: PlaylistId, before: Details },
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Details {
    title: String,
    description: String,
    visibility: Option<Visibility>,
}

pub fn create(at: Point<Pixels>, songs: Vec<VideoId>, window: &mut Window, cx: &mut App) {
    let details = Details {
        visibility: Some(Visibility::Private),
        ..Details::default()
    };
    open(at, Purpose::Create { songs }, details, window, cx);
}

/// Makes a playlist that begins with this song, if YouTube Music can keep it there.
pub fn create_with(at: Point<Pixels>, song: &Song, window: &mut Window, cx: &mut App) {
    let songs = vec![song.id.clone()];
    let window = window.window_handle();
    let open = move |cx: &mut App| {
        let _ = window.update(cx, |_, window, cx| create(at, songs, window, cx));
    };
    let title = texts::new_playlist().to_string();
    household::with(cx, |household, cx| {
        household.with_music(song, title, open, cx)
    });
}

pub fn edit(at: Point<Pixels>, header: &Header, window: &mut Window, cx: &mut App) {
    let Some(Tie::Owning { list, visibility }) = &header.tie else {
        return;
    };
    let details = Details {
        title: header.title.clone(),
        description: header.description.clone().unwrap_or_default(),
        visibility: *visibility,
    };
    let purpose = Purpose::Edit {
        list: list.clone(),
        before: details.clone(),
    };
    open(at, purpose, details, window, cx);
}

pub fn close(window: &mut Window, cx: &mut App) {
    let menu = Desk::of(cx).menu.clone();
    let Some((form, _)) = menu.read(cx).form().cloned() else {
        return;
    };
    menu.update(cx, |menu, cx| menu.show_form(None, cx));
    match &form.read(cx).focus_before {
        Some(before) => window.focus(&before.clone(), cx),
        None => Desk::rest_focus(window, cx),
    }
}

fn open(at: Point<Pixels>, purpose: Purpose, details: Details, window: &mut Window, cx: &mut App) {
    let focus_before = window.focused(cx);
    let form = cx.new(|cx| PlaylistForm::new(purpose, details, focus_before, window, cx));
    let name = form.read(cx).name.clone();
    let menu = Desk::of(cx).menu.clone();
    menu.update(cx, |menu, cx| menu.show_form(Some((form, at)), cx));
    name.update(cx, |name, cx| name.focus(window, cx));
}

impl PlaylistForm {
    fn new(
        purpose: Purpose,
        details: Details,
        focus_before: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(texts::playlist_name())
                .default_value(details.title)
        });
        cx.subscribe_in(&name, window, |form, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => form.save(window, cx),
            InputEvent::Change => {
                form.trouble = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(texts::playlist_description())
                .default_value(details.description)
        });
        Self {
            purpose,
            name,
            description,
            visibility: details.visibility,
            trouble: None,
            is_busy: false,
            focus_before,
        }
    }

    fn details(&self, cx: &App) -> Details {
        Details {
            title: self.name.read(cx).value().trim().to_owned(),
            description: self.description.read(cx).value().trim().to_owned(),
            visibility: self.visibility,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let details = self.details(cx);
        if self.is_busy {
            return;
        }
        if details.title.is_empty() {
            self.trouble = Some(texts::playlist_needs_name());
            self.name.update(cx, |name, cx| name.focus(window, cx));
            cx.notify();
            return;
        }
        let (form, handle) = (cx.entity().downgrade(), window.window_handle());
        let done = move |end: Result<(), Trouble>, cx: &mut App| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = form.update(cx, |form, cx| form.finish(end, window, cx));
            });
        };
        match &self.purpose {
            Purpose::Create { songs } => {
                let new = NewPlaylist {
                    title: details.title,
                    description: details.description,
                    visibility: details.visibility.unwrap_or_default(),
                    songs: songs.clone(),
                };
                household::with(cx, |household, cx| {
                    household.create_playlist(new, done, cx);
                });
            }
            Purpose::Edit { list, before } => {
                let edits = changes(before, &details);
                if edits.is_empty() {
                    window.defer(cx, close);
                    return;
                }
                let list = list.clone();
                household::with(cx, |household, cx| {
                    household.change_details(list, details.title, edits, done, cx);
                });
            }
        }
        self.is_busy = true;
        self.trouble = None;
        cx.notify();
    }

    fn finish(&mut self, end: Result<(), Trouble>, window: &mut Window, cx: &mut Context<Self>) {
        self.is_busy = false;
        match end {
            Ok(()) => {
                let me = cx.entity();
                let menu = Desk::of(cx).menu.read(cx);
                if menu.form().is_some_and(|(form, _)| *form == me) {
                    window.defer(cx, close);
                }
            }
            Err(trouble) => self.trouble = Some(describe(&trouble)),
        }
        cx.notify();
    }

    fn audience(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let choices = [
            (Visibility::Private, texts::visibility_private()),
            (Visibility::Unlisted, texts::visibility_unlisted()),
            (Visibility::Public, texts::visibility_public()),
        ];
        let choices = choices.into_iter().enumerate();
        choices
            .map(|(number, (visibility, label))| {
                let is_on = self.visibility == Some(visibility);
                let choose = cx.listener(move |form: &mut Self, _: &ClickEvent, _, cx| {
                    form.visibility = Some(visibility);
                    cx.notify();
                });
                chip(("audience", number), label, is_on, choose, cx)
            })
            .collect()
    }
}

impl Render for PlaylistForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, save) = match &self.purpose {
            Purpose::Create { .. } => (texts::new_playlist(), texts::create()),
            Purpose::Edit { .. } => (texts::edit_playlist(), texts::save_changes()),
        };
        let look = Look::of(cx);
        let (panel, raised, line) = (look.panel, look.raised, look.line());
        let (accent, muted) = (look.accent, look.muted);
        let (corners, field_corners) = (look.corners(12.0), look.corners(8.0));
        let field = || {
            div()
                .px(Space::Tight)
                .rounded(u(field_corners))
                .bg(raised.opacity(0.7))
                .edged(look)
        };
        let save = if self.is_busy { texts::loading() } else { save };
        div()
            .id("playlist-form")
            .role(Role::Form)
            .aria_label(title.clone())
            .test_support()
            .occlude()
            .w(u(WIDTH))
            .p(Space::Block)
            .flex()
            .flex_col()
            .gap(Space::Part)
            .rounded(u(corners))
            .bg(panel)
            .border_1()
            .border_color(line)
            .shadow_lg()
            .child(
                div()
                    .text_size(TextSize::Head)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading(title)),
            )
            .child(
                field().h(u(36.0)).flex().items_center().child(
                    Input::new(&self.name)
                        .appearance(false)
                        .aria_label(texts::playlist_name()),
                ),
            )
            .child(
                field().py(Space::Tight).child(
                    Textarea::new(&self.description)
                        .appearance(false)
                        .aria_label(texts::playlist_description()),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(Space::Close)
                    .child(
                        div()
                            .text_size(TextSize::Note)
                            .text_color(muted)
                            .child(texts::playlist_visibility()),
                    )
                    .child(
                        div()
                            .id("audience")
                            .role(Role::Group)
                            .aria_label(texts::playlist_visibility())
                            .flex()
                            .flex_wrap()
                            .gap(Space::Near)
                            .children(self.audience(cx)),
                    ),
            )
            .children(self.trouble.clone().map(|trouble| {
                div()
                    .id("form-trouble")
                    .role(Role::Alert)
                    .aria_label(trouble.clone())
                    .text_color(accent)
                    .child(trouble)
                    .told_at_once(true)
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(Space::Near)
                    .child(
                        Button::new("cancel-form", texts::cancel())
                            .press(|_, window, cx| close(window, cx)),
                    )
                    .child(
                        Button::new("save-form", save)
                            .main()
                            .press(cx.listener(|form, _, window, cx| form.save(window, cx))),
                    ),
            )
    }
}

fn changes(before: &Details, after: &Details) -> Vec<PlaylistEdit> {
    let title = (before.title != after.title).then(|| PlaylistEdit::Rename(after.title.clone()));
    let description = (before.description.trim() != after.description)
        .then(|| PlaylistEdit::Describe(after.description.clone()));
    let visibility = after
        .visibility
        .filter(|_| before.visibility != after.visibility);
    [title, description, visibility.map(PlaylistEdit::Show)]
        .into_iter()
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_changed_is_sent() {
        let before = Details {
            title: "Evening".into(),
            description: "Slow\n".into(),
            visibility: Some(Visibility::Private),
        };
        let same = Details {
            description: "Slow".into(),
            ..before.clone()
        };
        assert_eq!(changes(&before, &same), []);
        let after = Details {
            title: "Night".into(),
            description: String::new(),
            visibility: Some(Visibility::Public),
        };
        let all = [
            PlaylistEdit::Rename("Night".into()),
            PlaylistEdit::Describe(String::new()),
            PlaylistEdit::Show(Visibility::Public),
        ];
        assert_eq!(changes(&before, &after), all);
    }
}
