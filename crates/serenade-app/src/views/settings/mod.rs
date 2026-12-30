mod connections;

use std::env;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, FontWeight, Render, Role,
    SharedString, TestSupportExt, Window,
    component::{
        Disableable,
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    div,
    prelude::*,
};
use serenade_core::{
    Version,
    account::{AccountId, Tier},
    bans::Ban,
    brand,
    effects::Crossfade,
    provider::{Quality, QualityChoice},
    settings::{ColourChoice, InterfaceSize, Place, Settings, Shortcut, ThemeChoice, WhenClosed},
};

use serenade_innertube::SolverState;
use serenade_player::Order;
use serenade_store::Pin;

use self::connections::Fields;
use super::{account::set_private, dialog, page::set_shelf_hidden};
use crate::{
    arrangement::{Dialog, Side},
    crash::Reports,
    desk::Desk,
    downloads, household,
    keys::CloseTop,
    menus,
    notices::Notice,
    router::{self, Route},
    system::{ShortcutTrouble, StartEntry, StartState, act_label},
    texts,
    theme::{Look, ThemeFile},
    ui::{
        Button, EdgeExt, Edges, Icon, IconButton, Space, TextSize, Track, TrackEvent, heading,
        icon, prose, scrolling, u,
    },
    updates::{self, Step},
};

const CACHE_SIZES_MB: [u32; 6] = [0, 256, 1024, 4096, 10_240, 51_200];
const MB_IN_GB: u32 = 1024;
const TINT_STEPS: f32 = 100.0;
const SHORTCUTS: [Shortcut; 8] = [
    Shortcut::Toggle,
    Shortcut::Next,
    Shortcut::Previous,
    Shortcut::Louder,
    Shortcut::Quieter,
    Shortcut::Like,
    Shortcut::Mini,
    Shortcut::Show,
];
const SPONSORBLOCK: &str = "https://sponsor.ajay.app/";
/// A packed copy has it beside the program.
const LICENCES: &str = "licences.html";
const THIRD_PARTY: &str = "blob/main/THIRD_PARTY.md";

pub struct SettingsView {
    focus: FocusHandle,
    search: Option<Entity<InputState>>,
    fields: Option<Fields>,
    tint: Entity<Track>,
    crossfade: Entity<Track>,
    themes: Vec<String>,
    start: Option<StartState>,
}

struct Row {
    label: SharedString,
    hint: SharedString,
    control: AnyElement,
}

impl SettingsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let updates = Desk::of(cx).updates.clone();
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        let preferences = Desk::of(cx).preferences.clone();
        let playing = Desk::of(cx).playing.clone();
        cx.observe(&preferences, |view, _, cx| view.follow(cx))
            .detach();
        cx.observe(&playing, |view, _, cx| view.follow(cx)).detach();
        let household = Desk::of(cx).household.clone();
        cx.observe(&household, |_, _, cx| cx.notify()).detach();
        let downloads = Desk::of(cx).downloads.clone();
        cx.observe(&downloads, |_, _, cx| cx.notify()).detach();
        let shortcuts = Desk::of(cx).shortcuts.clone();
        cx.observe(&shortcuts, |_, _, cx| cx.notify()).detach();
        let connections = Desk::of(cx).connections.clone();
        cx.observe(&connections, |_, _, cx| cx.notify()).detach();
        cx.on_release(|_, cx| {
            let shortcuts = Desk::of(cx).shortcuts.clone();
            shortcuts.update(cx, |shortcuts, cx| shortcuts.stop_asking(cx));
        })
        .detach();
        let tint = cx.new(|cx| {
            Track::new(
                "tint",
                texts::tint(),
                TINT_STEPS,
                |part, _| format!("{:.0} %", part * TINT_STEPS).into(),
                cx,
            )
        });
        cx.subscribe(&tint, |_, _, event, cx| {
            let (TrackEvent::Moving(part) | TrackEvent::Set(part)) = event;
            let percent = (part * TINT_STEPS).round() as u8;
            Desk::change_settings(cx, |settings| settings.tint_percent = percent);
        })
        .detach();
        let crossfade = cx.new(|cx| {
            let steps = f32::from(Crossfade::LONGEST.seconds());
            let describe = move |part: f32, _: &App| crossfade_label((part * steps).round() as u8);
            Track::new("crossfade", texts::crossfade(), steps, describe, cx).resting_at(0.0)
        });
        cx.subscribe(&crossfade, |_, _, event, cx| {
            let (TrackEvent::Moving(part) | TrackEvent::Set(part)) = event;
            let seconds = part * f32::from(Crossfade::LONGEST.seconds());
            let crossfade = Crossfade::from(seconds.round() as u8);
            Desk::change_settings(cx, |settings| settings.crossfade_seconds = crossfade);
        })
        .detach();
        Desk::play(cx, serenade_player::Command::ListDevices);
        let themes = Desk::of(cx).folders.themes.as_deref();
        let mut view = Self {
            focus: cx.focus_handle(),
            search: None,
            fields: None,
            tint,
            crossfade,
            themes: themes.map(ThemeFile::names).unwrap_or_default(),
            start: start_state(cx),
        };
        view.follow(cx);
        view
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let settings = Desk::of(cx).preferences.read(cx).settings();
        let (percent, crossfade) = (settings.tint_percent, settings.crossfade_seconds);
        let is_off = Desk::of(cx).playing.read(cx).why_official().is_some();
        self.tint.update(cx, |track, cx| {
            track.show(f32::from(percent) / TINT_STEPS, cx);
        });
        self.crossfade.update(cx, |track, cx| {
            let longest = f32::from(Crossfade::LONGEST.seconds());
            track.show(f32::from(crossfade.seconds()) / longest, cx);
            track.switch_off(is_off, cx);
        });
        cx.notify();
    }

    fn accounts(cx: &App) -> Vec<Row> {
        let household = household::of(cx);
        let active = household.active().map(|account| account.id);
        let sign_in = |label: SharedString| {
            Button::new("add-account", label)
                .icon(Icon::SignIn)
                .press(|_, _, cx| router::open(Route::SignIn, cx))
        };
        if household.accounts().is_empty() {
            let sign_in = sign_in(texts::sign_in());
            return vec![row(texts::no_account(), texts::no_account_hint(), sign_in)];
        }
        let rows = household.accounts().iter().map(|account| {
            let (id, name) = (account.id, account.channel.name.clone());
            let tier = match account.tier {
                Tier::Free => texts::tier_free(),
                Tier::Premium => texts::tier_premium(),
            };
            let state = match active {
                _ if account.is_over => Some(texts::sign_in_is_over()),
                Some(active) if active == id => Some(texts::in_use()),
                _ => None,
            };
            let about = account.channel.handle.clone().map(SharedString::from);
            let hint: Vec<_> = about.into_iter().chain([tier]).chain(state).collect();
            let remove_it = {
                let (name, key) = (name.clone(), account.channel.key.clone());
                move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let own = downloads::of(cx).of_account(&key);
                    let labels = if own.is_empty() {
                        vec![(texts::remove_account_now(name.clone()), own)]
                    } else {
                        vec![
                            (
                                texts::remove_account_keep_downloads(name.clone()),
                                Vec::new(),
                            ),
                            (texts::remove_account_and_downloads(name.clone()), own),
                        ]
                    };
                    let told = texts::more_about(name.clone());
                    menus::show(told, event.position(), window, cx, move |menu, _, _| {
                        labels.into_iter().fold(menu, |menu, (label, downloads)| {
                            menu.item(menus::entry(Icon::Clear, label, move |_, cx| {
                                remove_account(id, downloads.clone(), cx);
                            }))
                        })
                    });
                }
            };
            let remove = Button::new(("remove-account", id.0), texts::remove_account());
            row(
                name.into(),
                hint.join(" · ").into(),
                remove.press(remove_it),
            )
        });
        let another = row(
            texts::another_account(),
            texts::another_account_hint(),
            sign_in(texts::add_account()),
        );
        rows.chain([another]).collect()
    }

    fn appearance(&self, settings: &Settings, cx: &mut Context<Self>) -> Vec<Row> {
        let themes = [
            (ThemeChoice::System, texts::theme_system()),
            (ThemeChoice::Light, texts::theme_light()),
            (ThemeChoice::Dark, texts::theme_dark()),
        ];
        let theme = menu_button(
            texts::theme(),
            "theme",
            settings.theme,
            &themes,
            |settings, theme| {
                settings.theme = theme;
            },
        );
        let colours = [
            (ColourChoice::Serenade, texts::colours_serenade()),
            (ColourChoice::Cover, texts::colours_cover()),
        ];
        let colours = menu_button(
            texts::colours(),
            "colours",
            settings.colours,
            &colours,
            |settings, colours| {
                settings.colours = colours;
            },
        );
        let sizes = InterfaceSize::ALL.map(|size| (size, format!("{} %", size.percent()).into()));
        let size = menu_button(
            texts::interface_size(),
            "interface-size",
            settings.interface_size,
            &sizes,
            |settings, size| settings.interface_size = size,
        );
        let files = [(None, texts::theme_file_none())].into_iter();
        let files: Vec<_> = files
            .chain(
                self.themes
                    .iter()
                    .map(|name| (Some(name.clone()), name.clone().into())),
            )
            .collect();
        let file = menu_button(
            texts::theme_file(),
            "theme-file",
            settings.theme_file.clone(),
            &files,
            |settings, file| settings.theme_file = file,
        );
        let folder = Desk::of(cx).folders.themes.clone();
        let file = div()
            .flex()
            .gap(Space::Near)
            .children(folder.map(|folder| {
                Button::new("theme-folder", texts::open_folder()).press(move |_, _, cx| {
                    if std::fs::create_dir_all(&folder).is_ok() {
                        cx.reveal_path(&folder);
                    }
                })
            }))
            .child(file);
        let percent = format!("{} %", settings.tint_percent);
        let tint = slider(&self.tint, percent.into());
        vec![
            row(texts::theme(), texts::theme_hint(), theme),
            row(texts::interface_size(), texts::interface_size_hint(), size),
            row(texts::colours(), texts::colours_hint(), colours),
            row(texts::tint(), texts::tint_hint(), tint),
            row(texts::theme_file(), texts::theme_file_hint(), file),
        ]
    }

    fn playback(&self, settings: &Settings, cx: &mut Context<Self>) -> Vec<Row> {
        let qualities = [
            (QualityChoice::Auto, texts::quality_auto()),
            (QualityChoice::High, texts::quality_high()),
            (QualityChoice::Normal, texts::quality_normal()),
            (QualityChoice::Low, texts::quality_low()),
        ];
        let quality = menu_button(
            texts::quality(),
            "quality",
            settings.quality,
            &qualities,
            |settings, quality| {
                settings.quality = quality;
            },
        );
        let playing = Desk::of(cx).playing.read(cx);
        let rests = playing.why_official().map(|_| texts::sound_rests());
        let hint = |usual: SharedString| rests.clone().unwrap_or(usual);
        let devices = playing.now().devices.clone();
        let mut choices = vec![(None, texts::device_default())];
        choices.extend(
            devices
                .into_iter()
                .map(|device| (Some(device.id.0), device.name.into())),
        );
        if let Some(chosen) = &settings.output_device
            && !choices.iter().any(|(id, _)| id.as_ref() == Some(chosen))
        {
            choices.push((Some(chosen.clone()), texts::device_missing()));
        }
        let device = menu_button(
            texts::device(),
            "device",
            settings.output_device.clone(),
            &choices,
            |settings, device| settings.output_device = device,
        );
        let device = device.off_because(rests.clone());
        let crossfade = slider(
            &self.crossfade,
            crossfade_label(settings.crossfade_seconds.seconds()),
        );
        let skip_silence = Switch::new("skip-silence")
            .checked(settings.skip_silence)
            .disabled(rests.is_some())
            .accessibility_label(texts::skip_silence())
            .on_click(|is_on, _, cx| {
                let is_on = *is_on;
                Desk::change_settings(cx, |settings| settings.skip_silence = is_on);
            });
        let sound = Button::new("open-sound", texts::open()).press(|_, window, cx| {
            Desk::arrange(cx, |arrangement| arrangement.open(Side::Sound));
            window.refresh();
        });
        vec![
            row(texts::quality(), quality_hint(cx), quality),
            row(texts::device(), hint(texts::device_hint()), device),
            row(
                texts::equalizer_and_more(),
                texts::equalizer_and_more_hint(),
                sound,
            ),
            row(texts::crossfade(), hint(texts::crossfade_hint()), crossfade),
            row(
                texts::skip_silence(),
                hint(texts::skip_silence_hint()),
                skip_silence,
            ),
            row(
                texts::pause_on_unplug(),
                texts::pause_on_unplug_hint(),
                switch(
                    "pause-on-unplug",
                    texts::pause_on_unplug(),
                    settings.pause_on_unplug,
                    |settings, is_on| settings.pause_on_unplug = is_on,
                ),
            ),
            row(
                texts::videos_in_own_window(),
                texts::videos_in_own_window_hint(brand::NAME),
                switch(
                    "videos-in-own-window",
                    texts::videos_in_own_window(),
                    settings.videos_in_own_window,
                    |settings, is_on| settings.videos_in_own_window = is_on,
                ),
            ),
            row(
                texts::prefer_album_version(),
                texts::prefer_album_version_hint(),
                switch(
                    "prefer-album-version",
                    texts::prefer_album_version(),
                    settings.prefer_album_version,
                    |settings, is_on| settings.prefer_album_version = is_on,
                ),
            ),
            row(
                texts::skip_parts_without_music(),
                texts::skip_parts_without_music_hint(),
                switch(
                    "skip-parts-without-music",
                    texts::skip_parts_without_music(),
                    settings.skip_parts_without_music,
                    |settings, is_on| settings.skip_parts_without_music = is_on,
                ),
            ),
            row(
                texts::skip_disliked(),
                texts::skip_disliked_hint(),
                switch(
                    "skip-disliked",
                    texts::skip_disliked(),
                    settings.skip_disliked,
                    |settings, is_on| settings.skip_disliked = is_on,
                ),
            ),
            row(
                texts::similar_at_end(),
                texts::similar_at_end_hint(),
                switch(
                    "similar-at-end",
                    texts::similar_at_end(),
                    settings.similar_songs_at_end,
                    |settings, is_on| settings.similar_songs_at_end = is_on,
                ),
            ),
        ]
    }

    fn windows(&self, settings: &Settings, cx: &mut Context<Self>) -> Vec<Row> {
        let choices = [
            (Some(WhenClosed::Tray), texts::keep_playing()),
            (Some(WhenClosed::Quit), texts::quit()),
        ];
        let when_closed = settings.when_closed.or(Some(WhenClosed::Tray));
        let when_closed = menu_button(
            texts::when_closed(),
            "when-closed",
            when_closed,
            &choices,
            |settings, chosen| {
                settings.when_closed = chosen;
            },
        );
        let start = self.start.map(|start| {
            let hint = match start {
                StartState::HeldBack => texts::start_is_held_back(brand::NAME),
                StartState::On | StartState::Off => texts::start_with_windows_hint(),
            };
            let switch = Switch::new("start-with-windows")
                .checked(start == StartState::On)
                .accessibility_label(texts::start_with_windows())
                .on_click(cx.listener(|view, is_on: &bool, _, cx| view.set_start(*is_on, cx)));
            row(texts::start_with_windows(), hint, switch)
        });
        let progress = switch(
            "taskbar-progress",
            texts::taskbar_progress(),
            settings.taskbar_progress,
            |settings, is_on| settings.taskbar_progress = is_on,
        );
        [
            Some(row(
                texts::when_closed(),
                texts::when_closed_hint(),
                when_closed,
            )),
            start,
            Some(row(
                texts::taskbar_progress(),
                texts::taskbar_progress_hint(brand::NAME),
                progress,
            )),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn set_start(&mut self, is_on: bool, cx: &mut Context<Self>) {
        if let Some(entry) = &Desk::of(cx).start_entry
            && let Err(error) = entry.set(is_on)
        {
            tracing::warn!(%error, "the start with Windows was not changed");
            Notice::problem(texts::cannot_start_with_windows()).show(cx);
        }
        self.start = start_state(cx);
        cx.notify();
    }

    fn shortcuts(settings: &Settings, cx: &App) -> Vec<Row> {
        let shortcuts = Desk::of(cx).shortcuts.read(cx);
        let rows = SHORTCUTS.into_iter().enumerate().map(|(number, shortcut)| {
            let label = act_label(shortcut);
            let keys = settings.shortcuts.get(&shortcut);
            let is_asking = shortcuts.is_asking(shortcut);
            let hint = match (shortcuts.trouble(shortcut, cx), keys) {
                _ if is_asking => texts::press_keys(),
                (Some(trouble), _) => trouble_with_keys(trouble),
                (None, Some(_)) => texts::keys_work(),
                (None, None) => texts::no_keys(),
            };
            let shown = match keys {
                _ if is_asking => texts::waiting_for_keys(),
                Some(keys) => keys.clone().into(),
                None => texts::choose_keys(),
            };
            let choose = Button::new(("choose-keys", number), shown).press(move |_, _, cx| {
                let shortcuts = Desk::of(cx).shortcuts.clone();
                shortcuts.update(cx, |shortcuts, cx| shortcuts.ask(shortcut, cx));
            });
            let remove =
                IconButton::new(("remove-keys", number), Icon::Close, texts::remove_keys())
                    .size(14.0, 26.0)
                    .press(move |_, _, cx| {
                        let shortcuts = Desk::of(cx).shortcuts.clone();
                        shortcuts.update(cx, |shortcuts, cx| shortcuts.clear(shortcut, cx));
                    });
            let control = div()
                .flex()
                .items_center()
                .gap(Space::Near)
                .children(keys.filter(|_| !is_asking).map(|_| remove))
                .child(choose);
            row(label, hint, control)
        });
        let about = row(texts::shortcuts_about(), texts::shortcuts_hint(), div());
        [about].into_iter().chain(rows).collect()
    }

    fn never_play(settings: &Settings) -> Vec<Row> {
        let bans = settings.never_play.iter().enumerate();
        let rows = bans.map(|(number, ban)| {
            let kind = match ban {
                Ban::Song { .. } => texts::kind_song(),
                Ban::Artist(_) => texts::kind_artist(),
            };
            let name = ban.name().to_owned();
            let label = texts::remove_ban();
            let ban = ban.clone();
            let lift = Button::new(("lift-ban", number), label);
            let lift = lift.press(move |_, _, cx| menus::set_ban(ban.clone(), false, cx));
            row(name.into(), kind, lift)
        });
        let about = row(texts::never_play_list(), texts::never_play_hint(), div());
        [about].into_iter().chain(rows).collect()
    }

    fn places(settings: &Settings) -> Vec<Row> {
        let entries = [
            (Place::Explore, "show-explore", texts::explore()),
            (Place::Library, "show-library", texts::library()),
            (Place::Liked, "show-liked", texts::liked_songs()),
            (Place::Downloads, "show-downloads", texts::downloads()),
            (Place::Videos, "show-videos", texts::saved_from_youtube()),
            (Place::Playlists, "show-playlists", texts::playlists()),
        ];
        let entries = entries.into_iter().map(|(place, id, label)| {
            let is_shown = !settings.hidden_places.contains(&place);
            let show = switch(id, label.clone(), is_shown, move |settings, is_shown| {
                if is_shown {
                    settings.hidden_places.remove(&place);
                } else {
                    settings.hidden_places.insert(place);
                }
            });
            row(label, texts::place_hint(), show)
        });
        let shelves = settings.hidden_shelves.iter().enumerate();
        let shelves = shelves.map(|(number, title)| {
            let label = title.clone().into();
            let title = title.clone();
            let show = Button::new(("show-shelf", number), texts::show_again())
                .press(move |_, _, cx| set_shelf_hidden(title.clone(), false, cx));
            row(label, texts::hidden_shelf_hint(), show)
        });
        let about = row(texts::home_shelves(), texts::home_shelves_hint(), div());
        entries.chain([about]).chain(shelves).collect()
    }

    fn storage(settings: &Settings, cx: &mut Context<Self>) -> Vec<Row> {
        let mut sizes: Vec<_> = CACHE_SIZES_MB
            .into_iter()
            .map(|size| (size, limit_label(size)))
            .collect();
        let chosen = settings.song_cache_mb;
        if !CACHE_SIZES_MB.contains(&chosen) {
            sizes.push((chosen, limit_label(chosen)));
            sizes.sort_by_key(|(size, _)| *size);
        }
        let size = menu_button(
            texts::cache_size(),
            "cache-size",
            chosen,
            &sizes,
            |settings, size| {
                settings.song_cache_mb = size;
            },
        );
        let used = Desk::of(cx).songs.as_ref().map(|songs| {
            let used = downloads::size_label(songs.cached_bytes()).to_string();
            texts::cache_used(used)
        });
        let qualities = [
            (Quality::High, texts::quality_high()),
            (Quality::Normal, texts::quality_normal()),
            (Quality::Low, texts::quality_low()),
        ];
        let download_quality = menu_button(
            texts::download_quality(),
            "download-quality",
            settings.save_quality,
            &qualities,
            |settings, quality| settings.save_quality = quality,
        );
        let on_metered = switch(
            "download-on-metered",
            texts::download_on_metered(),
            settings.save_on_metered,
            |settings, is_on| settings.save_on_metered = is_on,
        );
        let forget = Button::new("forget-searches", texts::clear()).press(|_, _, cx| {
            if let Some(store) = &Desk::of(cx).store {
                store.forget_all_searches();
                Notice::news(texts::searches_cleared()).show(cx);
            }
        });
        vec![
            downloads_row(cx),
            row(
                texts::download_quality(),
                texts::download_quality_hint(),
                download_quality,
            ),
            row(
                texts::download_on_metered(),
                texts::download_on_metered_hint(),
                on_metered,
            ),
            row(
                texts::cache_size(),
                used.unwrap_or_else(texts::cache_size_hint),
                size,
            ),
            row(texts::past_searches(), texts::past_searches_hint(), forget),
        ]
    }

    fn privacy(settings: &Settings, cx: &mut Context<Self>) -> Vec<Row> {
        let logs = Desk::of(cx).folders.logs.clone();
        let logs = Button::new("logs", texts::open_folder()).press(move |_, _, cx| {
            if let Some(logs) = &logs {
                cx.reveal_path(logs);
            }
        });
        let forget = Button::new("forget-plays", texts::clear()).press(|_, _, cx| {
            household::of(cx).registry.forget_local_plays();
            Notice::news(texts::history_cleared()).show(cx);
        });
        let private_mode = Switch::new("private-mode")
            .checked(settings.is_private)
            .accessibility_label(texts::private_mode())
            .on_click(|is_on, _, cx| set_private(*is_on, cx));
        let (updates_label, updates_hint) = updates::of(cx).wording();
        vec![
            row(
                texts::private_mode(),
                texts::private_mode_hint(),
                private_mode,
            ),
            row(
                texts::record_plays(),
                texts::record_plays_hint(),
                switch(
                    "record-plays",
                    texts::record_plays(),
                    settings.record_plays,
                    |settings, is_on| settings.record_plays = is_on,
                ),
            ),
            row(texts::local_history(), texts::local_history_hint(), forget),
            row(
                texts::fetch_fixes(),
                texts::fetch_fixes_hint(),
                switch(
                    "fetch-fixes",
                    texts::fetch_fixes(),
                    settings.fetch_fixes,
                    |settings, is_on| settings.fetch_fixes = is_on,
                ),
            ),
            row(
                texts::lrclib_lyrics(),
                texts::lrclib_lyrics_hint(),
                switch(
                    "lrclib-lyrics",
                    texts::lrclib_lyrics(),
                    settings.lrclib_lyrics,
                    |settings, is_on| settings.lrclib_lyrics = is_on,
                ),
            ),
            row(
                updates_label.clone(),
                updates_hint,
                switch(
                    "check-updates",
                    updates_label,
                    settings.check_updates,
                    |settings, is_on| settings.check_updates = is_on,
                ),
            ),
            row(texts::log_files(), texts::log_files_hint(), logs),
            crash_reports(cx),
        ]
    }

    fn about(cx: &App) -> Vec<Row> {
        let source = Button::new("source", texts::source_code())
            .icon(Icon::Open)
            .press(|_, _, cx| cx.open_url(brand::REPOSITORY));
        let licences = Button::new("licences", texts::show_licences())
            .icon(Icon::Open)
            .press(|_, _, cx| show_licences(cx));
        let sponsorblock = Button::new("sponsorblock", texts::open_website())
            .icon(Icon::Open)
            .press(|_, _, cx| cx.open_url(SPONSORBLOCK));
        let rows = [
            row(
                format!("{} {}", brand::NAME, Version::own()).into(),
                texts::about_hint(),
                source,
            ),
            new_versions(cx),
            row(texts::licences(), texts::licences_hint(), licences),
            row(
                texts::sponsorblock(),
                texts::sponsorblock_hint(),
                sponsorblock,
            ),
        ];
        rows.into_iter().chain(connections::credit(cx)).collect()
    }

    fn leave_search(&mut self, _: &CloseTop, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.search_field(window, cx);
        if search.read(cx).value().is_empty() {
            cx.propagate();
        } else {
            search.update(cx, |search, cx| search.set_value("", window, cx));
            cx.notify();
        }
    }

    fn search_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(search) = &self.search {
            return search.clone();
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(texts::search_settings()));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.search = Some(search.clone());
        search
    }
}

fn show_licences(cx: &App) {
    let program = env::current_exe().ok();
    let page = program.map(|program| program.with_file_name(LICENCES));
    match page.filter(|page| page.exists()) {
        Some(page) => cx.open_with_system(&page),
        None => cx.open_url(&format!("{}/{THIRD_PARTY}", brand::REPOSITORY)),
    }
}

fn new_versions(cx: &App) -> Row {
    let updates = updates::of(cx);
    let hint = match (updates.step(), updates.found()) {
        (Step::Looking, _) => texts::new_versions_looking(),
        (Step::Failed(why), _) => texts::new_versions_failed(why.to_string()),
        (_, Some(update)) => texts::new_versions_found(update.version.to_string()),
        (Step::IsNewest, None) => texts::new_versions_none(),
        (_, None) => texts::new_versions_hint(),
    };
    let button = match updates.found() {
        Some(update) => Button::new("offer-update", texts::update_to(update.version.to_string()))
            .main()
            .press(|_, _, cx| updates::offer(cx)),
        None => Button::new("look-for-update", texts::look_now())
            .press(|_, _, cx| updates::with(cx, |updates, cx| updates.look(cx))),
    };
    row(texts::new_versions(), hint, button)
}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search_field(window, cx);
        let wanted = search.read(cx).value().trim().to_lowercase();
        let fields = match &self.fields {
            Some(fields) => fields.clone(),
            None => self.fields.insert(Fields::new(window, cx)).clone(),
        };
        let settings = Desk::of(cx).preferences.read(cx).settings().clone();
        let groups = [
            (texts::accounts(), Self::accounts(cx)),
            (texts::appearance(), self.appearance(&settings, cx)),
            (texts::home_and_sidebar(), Self::places(&settings)),
            (texts::playback(), self.playback(&settings, cx)),
            (texts::in_windows(), self.windows(&settings, cx)),
            (texts::shortcuts(), Self::shortcuts(&settings, cx)),
            (
                texts::connections(),
                connections::rows(&settings, &fields, cx),
            ),
            (texts::never_play(), Self::never_play(&settings)),
            (texts::storage(), Self::storage(&settings, cx)),
            (texts::privacy(), Self::privacy(&settings, cx)),
            (texts::about(), Self::about(cx)),
        ];
        let look = Look::of(cx);
        let (muted, raised, line) = (look.muted, look.raised, look.line());
        let (corners, edges) = (look.corners(10.0), Edges::from(look));
        let mut found_any = false;
        let mut page = div().flex().flex_col().gap(Space::Wide).max_w(u(760.0));
        for (title, rows) in groups {
            let is_match = |text: &SharedString| text.to_lowercase().contains(&wanted);
            let shows_all = wanted.is_empty() || is_match(&title);
            let rows: Vec<_> = rows
                .into_iter()
                .filter(|row| shows_all || is_match(&row.label) || is_match(&row.hint))
                .collect();
            if rows.is_empty() {
                continue;
            }
            found_any = true;
            let last = rows.len() - 1;
            let rows = rows.into_iter().enumerate().map(|(number, row)| {
                div()
                    .id(("row", number))
                    .role(Role::Group)
                    .aria_label(row.label.clone())
                    .px(Space::Block)
                    .py(Space::Part)
                    .flex()
                    .items_center()
                    .gap(Space::Wide)
                    .when(number < last, |row| row.border_b_1().border_color(line))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::MEDIUM).child(row.label))
                            .child(
                                div()
                                    .text_size(TextSize::Note)
                                    .text_color(muted)
                                    .child(prose(row.hint)),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w(gpui_kit::relative(0.55))
                            .child(row.control),
                    )
            });
            page = page.child(
                div()
                    .id(gpui_kit::ElementId::Name(title.clone()))
                    .child(
                        div()
                            .mb(Space::Near)
                            .text_size(TextSize::Head)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading(title)),
                    )
                    .child(
                        div()
                            .rounded(u(corners))
                            .bg(raised.opacity(0.5))
                            .edged(edges)
                            .children(rows),
                    ),
            );
        }
        let area = div()
            .id("settings-page")
            .role(Role::Main)
            .aria_label(texts::settings())
            .track_focus(&self.focus)
            .size_full();
        scrolling(area, "settings-scroll", window, cx)
            .test_support()
            .px(Space::Wide)
            .pt(Space::Wide)
            .pb(Space::Wide)
            .child(
                div()
                    .max_w(u(760.0))
                    .mb(Space::Block)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::Block)
                    .child(
                        div()
                            .text_size(TextSize::Page)
                            .font_weight(FontWeight::BOLD)
                            .child(heading(texts::settings())),
                    )
                    .child(
                        div()
                            .on_action(cx.listener(Self::leave_search))
                            .w(u(260.0))
                            .h(u(34.0))
                            .px(Space::Tight)
                            .flex()
                            .items_center()
                            .rounded(u(corners - 2.0))
                            .bg(raised.opacity(0.7))
                            .edged(edges)
                            .child(
                                Input::new(&search)
                                    .appearance(false)
                                    .aria_label(texts::search_settings())
                                    .prefix(icon(Icon::Search, 16.0).text_color(muted))
                                    .cleanable(true),
                            ),
                    ),
            )
            .child(page)
            .when(!found_any, |page| {
                page.child(
                    div()
                        .text_color(muted)
                        .child(prose(texts::no_such_setting())),
                )
            })
    }
}

fn row(label: SharedString, hint: SharedString, control: impl IntoElement) -> Row {
    Row {
        label,
        hint,
        control: control.into_any_element(),
    }
}

fn start_state(cx: &App) -> Option<StartState> {
    let entry = Desk::of(cx).start_entry.as_ref();
    entry.map(StartEntry::state)
}

fn trouble_with_keys(trouble: ShortcutTrouble) -> SharedString {
    match trouble {
        ShortcutTrouble::InUse => texts::keys_in_use(),
        ShortcutTrouble::OfWindows => texts::keys_of_windows(),
        ShortcutTrouble::NeedsModifier => texts::keys_need_modifier(),
        ShortcutTrouble::Unusable => texts::keys_unusable(),
        ShortcutTrouble::Own(other) => texts::keys_are_own(act_label(other).to_string()),
    }
}

fn downloads_row(cx: &App) -> Row {
    let downloads = downloads::of(cx);
    if downloads.is_empty() {
        let show = Button::new("downloads-page", texts::show_downloads());
        let show = show.press(|_, _, cx| router::open(Route::Downloads, cx));
        return row(texts::downloads(), texts::nothing_downloaded(), show);
    }
    let remove = Button::new("remove-downloads", texts::remove_all());
    let remove = remove.press(|event: &ClickEvent, window, cx| {
        let told = texts::more_about(texts::downloads().to_string());
        menus::show(told, event.position(), window, cx, |menu, _, _| {
            let label = texts::remove_all_downloads();
            menu.item(menus::entry(Icon::Clear, label, |_, cx| {
                let lists = downloads::of(cx).view().lists.clone();
                let pins = lists.iter().map(|list| list.pin.clone()).collect();
                downloads::order(Order::Remove(pins), cx);
            }))
        });
    });
    row(texts::downloads(), downloads.size(), remove)
}

fn crash_reports(cx: &App) -> Row {
    let reports = Desk::of(cx).folders.crashes.clone();
    let newest = reports.as_ref().and_then(Reports::newest);
    let show = newest.map(|report| {
        Button::new("show-report", texts::show_report())
            .press(move |_, _, cx| dialog::show(Dialog::CrashReport(report.clone()), cx))
    });
    let open = Button::new("crashes", texts::open_folder()).press(move |_, _, cx| {
        if let Some(reports) = &reports {
            cx.reveal_path(reports.folder());
        }
    });
    let buttons = div().flex().gap(Space::Near).children(show).child(open);
    row(texts::crash_reports(), texts::crash_reports_hint(), buttons)
}

fn remove_account(account: AccountId, downloads: Vec<Pin>, cx: &mut App) {
    if !downloads.is_empty() {
        downloads::order(Order::Remove(downloads), cx);
    }
    household::with(cx, |household, cx| household.remove(account, cx));
}

fn quality_hint(cx: &App) -> SharedString {
    let household = household::of(cx);
    let account = household.signed_in();
    let is_premium = account.is_some_and(|account| account.tier == Tier::Premium);
    match household.solver() {
        SolverState::Preparing if is_premium => texts::quality_preparing(),
        SolverState::Failed if is_premium => texts::quality_failed(),
        _ => texts::quality_hint(),
    }
}

fn menu_button<T: Clone + PartialEq + 'static>(
    told: SharedString,
    id: &'static str,
    chosen: T,
    choices: &[(T, SharedString)],
    set: impl Fn(&mut Settings, T) + Copy + 'static,
) -> Button {
    let label = choices
        .iter()
        .find(|(value, _)| *value == chosen)
        .map(|(_, label)| label.clone());
    let choices = choices.to_vec();
    Button::new(id, label.unwrap_or_default())
        .icon(Icon::Down)
        .press(move |event: &ClickEvent, window, cx| {
            let (choices, chosen) = (choices.clone(), chosen.clone());
            let told = told.clone();
            menus::show(told, event.position(), window, cx, move |menu, _, _| {
                choices.into_iter().fold(menu, |menu, (value, label)| {
                    let is_chosen = value == chosen;
                    menu.item(menus::choice(label, is_chosen, move |_, cx| {
                        let value = value.clone();
                        Desk::change_settings(cx, |settings| set(settings, value));
                    }))
                })
            });
        })
}

fn slider(track: &Entity<Track>, value: SharedString) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(Space::Near)
        .child(div().w(u(160.0)).child(track.clone()))
        .child(div().w(u(44.0)).text_right().child(value))
}

fn crossfade_label(seconds: u8) -> SharedString {
    match seconds {
        0 => texts::crossfade_off(),
        seconds => texts::seconds(seconds),
    }
}

fn switch(
    id: &'static str,
    label: SharedString,
    is_on: bool,
    set: impl Fn(&mut Settings, bool) + 'static,
) -> impl IntoElement {
    Switch::new(id)
        .checked(is_on)
        .accessibility_label(label)
        .on_click(move |is_on, _, cx| Desk::change_settings(cx, |settings| set(settings, *is_on)))
}

fn limit_label(mb: u32) -> SharedString {
    match mb {
        0 => texts::cache_off(),
        mb if mb % MB_IN_GB == 0 => texts::gigabytes(mb / MB_IN_GB),
        mb => texts::megabytes(mb),
    }
}
