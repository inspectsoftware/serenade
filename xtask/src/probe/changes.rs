use serenade_core::{
    PageId, PlaylistId, VideoId,
    account::{Opinion, Tie, Visibility, Wish},
    catalogue::{Page, PageLink, Song},
};
use serenade_innertube::{
    Added, NewPlaylist, PlaylistEdit, Session, Tube,
    request::catalogue::{HISTORY, OWN_SONGS},
};

use super::{TEST_SONG, library, report, sooner_or_later, verdict};
use crate::Failure;

const ALBUM: &str = "MPREb_7ltM34kr0mH";
const ARTIST: &str = "UCRr1xG_2WIDs18a6cIiCxeA";
const TITLE: &str = "Serenade checks this";
const NEW_TITLE: &str = "Serenade has checked this";

pub async fn ask(tube: &Tube, session: &Session) -> Result<(), Failure> {
    let outcomes = [
        report("opinion", opinion(tube, session).await),
        report("song kept", keep(tube, session).await),
        report("album saved", save(tube, session).await),
        report("artist followed", follow(tube, session).await),
        report("own playlist", playlist(tube).await),
    ];
    verdict(outcomes.into_iter().filter(|it| !it).count())
}

async fn open(tube: &Tube, id: &str) -> Result<Page, Failure> {
    let id = PageId::parse(id).ok_or("the page id is wrong")?;
    Ok(tube.page(&PageLink { id, params: None }).await?)
}

fn tie(page: &Page) -> Option<Tie> {
    page.header.as_ref()?.tie.clone()
}

async fn opinion(tube: &Tube, session: &Session) -> Result<String, Failure> {
    let song = VideoId::parse(TEST_SONG).ok_or("the test song has a wrong id")?;
    let before = tube.opinion_of(&song).await?;
    for opinion in [
        Opinion::Liked,
        Opinion::Disliked,
        Opinion::Neutral,
        Opinion::Liked,
        before,
    ] {
        let wish = Wish::Opinion {
            song: song.clone(),
            opinion,
        };
        tube.fulfil(session, &wish).await?;
        sooner_or_later(&format!("{opinion:?}"), async || {
            Ok(tube.opinion_of(&song).await? == opinion)
        })
        .await?;
    }
    Ok(format!("every one arrives, back at {before:?}"))
}

async fn keep(tube: &Tube, session: &Session) -> Result<String, Failure> {
    let find = async |id: Option<&VideoId>| -> Result<Song, Failure> {
        let album = open(tube, ALBUM).await?;
        let songs = library::songs(&album);
        let mut songs = songs.into_iter();
        let found = match id {
            Some(id) => songs.find(|song| song.id == *id),
            None => songs.find(|song| song.marks.library.is_some()),
        };
        Ok(found.ok_or("no song tells its library state")?.clone())
    };
    let song = find(None).await?;
    let is_kept = song.marks.library.as_ref().is_some_and(|it| it.is_kept);
    for wanted in [!is_kept, is_kept] {
        let mark = find(Some(&song.id)).await?.marks.library;
        let mark = mark.ok_or("the song lost its library state")?;
        let wish = Wish::Keep {
            song: song.id.clone(),
            is_kept: wanted,
            token: mark.token(wanted).to_owned(),
        };
        tube.fulfil(session, &wish).await?;
        sooner_or_later("the library", async || {
            let mark = find(Some(&song.id)).await?.marks.library;
            Ok(mark.is_some_and(|it| it.is_kept == wanted))
        })
        .await?;
        sooner_or_later("the songs of the library", async || {
            let page = open(tube, OWN_SONGS).await?;
            let is_there = library::songs(&page).iter().any(|it| it.id == song.id);
            Ok(is_there == wanted)
        })
        .await?;
    }
    Ok(format!("both ways, back at {is_kept}"))
}

async fn save(tube: &Tube, session: &Session) -> Result<String, Failure> {
    let look = async || -> Result<(PlaylistId, bool), Failure> {
        match tie(&open(tube, ALBUM).await?) {
            Some(Tie::Saving { list, is_saved }) => Ok((list, is_saved)),
            other => Err(format!("the album has another button: {other:?}").into()),
        }
    };
    let (list, before) = look().await?;
    for wanted in [!before, before] {
        let wish = Wish::Save {
            list: list.clone(),
            is_saved: wanted,
        };
        tube.fulfil(session, &wish).await?;
        sooner_or_later("the album", async || Ok(look().await?.1 == wanted)).await?;
    }
    Ok(format!("both ways, back at {before}"))
}

async fn follow(tube: &Tube, session: &Session) -> Result<String, Failure> {
    let look = async || -> Result<(PageId, bool), Failure> {
        match tie(&open(tube, ARTIST).await?) {
            Some(Tie::Following {
                channel,
                is_followed,
            }) => Ok((channel, is_followed)),
            other => Err(format!("the artist has another button: {other:?}").into()),
        }
    };
    let (channel, before) = look().await?;
    for wanted in [!before, before] {
        let wish = Wish::Follow {
            channel: channel.clone(),
            is_followed: wanted,
        };
        tube.fulfil(session, &wish).await?;
        sooner_or_later("the artist", async || Ok(look().await?.1 == wanted)).await?;
    }
    Ok(format!("both ways, back at {before}"))
}

async fn playlist(tube: &Tube) -> Result<String, Failure> {
    let album = open(tube, ALBUM).await?;
    let songs: Vec<_> = library::songs(&album)
        .into_iter()
        .take(4)
        .map(|song| song.id.clone())
        .collect();
    let [one, two, three, four] = songs.as_slice() else {
        return Err("the album is too short".into());
    };
    let new = NewPlaylist {
        title: TITLE.to_owned(),
        description: String::new(),
        visibility: Visibility::Private,
        songs: vec![one.clone(), two.clone()],
    };
    let list = tube.create_playlist(&new).await?;
    let outcome = change(tube, &list, [one, two, three, four]).await;
    tube.delete_playlist(&list).await?;
    outcome?;
    sooner_or_later("the deleted list", async || {
        Ok(open(tube, list.page().as_str()).await.is_err())
    })
    .await?;
    Ok("created, filled, sorted, described and deleted".to_owned())
}

async fn change(tube: &Tube, list: &PlaylistId, songs: [&VideoId; 4]) -> Result<(), Failure> {
    let [one, two, three, four] = songs;
    let page = async || open(tube, list.page().as_str()).await;
    let has_songs = async |wanted: &[&VideoId]| {
        sooner_or_later("the songs of the list", async || {
            let page = page().await?;
            let ids = library::songs(&page).into_iter().map(|song| &song.id);
            Ok(ids.eq(wanted.iter().copied()))
        })
        .await
    };
    has_songs(&[one, two]).await?;
    match tie(&page().await?) {
        Some(Tie::Owning {
            visibility: Some(Visibility::Private),
            ..
        }) => {}
        other => return Err(format!("the list looks foreign: {other:?}").into()),
    }
    let both = [three.clone(), four.clone()];
    if tube.add_to_playlist(list, &both, false).await? != Added::All {
        return Err("new songs were taken for doubles".into());
    }
    has_songs(&[one, two, three, four]).await?;
    let double = [one.clone()];
    if tube.add_to_playlist(list, &double, false).await? != Added::SomeAreThere {
        return Err("a double was not noticed".into());
    }
    tube.add_to_playlist(list, &double, true).await?;
    has_songs(&[one, two, three, four, one]).await?;
    let shown = page().await?;
    let entries: Vec<_> = library::songs(&shown)
        .into_iter()
        .filter_map(|song| song.marks.playlist_entry.clone())
        .collect();
    let [first, _, third, _, fifth] = entries.as_slice() else {
        return Err("the rows do not name their entries".into());
    };
    let edits = [
        PlaylistEdit::Remove {
            song: one.clone(),
            entry: fifth.clone(),
        },
        PlaylistEdit::Move {
            entry: third.clone(),
            before: Some(first.clone()),
        },
        PlaylistEdit::Rename(NEW_TITLE.to_owned()),
        PlaylistEdit::Describe("A <b>short</b> look".to_owned()),
        PlaylistEdit::Show(Visibility::Unlisted),
    ];
    tube.edit_playlist(list, &edits).await?;
    has_songs(&[three, one, two, four]).await?;
    sooner_or_later("the new name", async || {
        let header = page().await?.header.ok_or("the list has no header")?;
        let is_shown = matches!(
            header.tie,
            Some(Tie::Owning {
                visibility: Some(Visibility::Unlisted),
                ..
            })
        );
        let description = header.description.unwrap_or_default();
        Ok(header.title == NEW_TITLE && is_shown && description.contains("short"))
    })
    .await
}

/// Takes the newest play of a song out of the history again.
pub async fn forget(tube: &Tube, song: &VideoId) -> Result<(), Failure> {
    let count = async || -> Result<(usize, Option<String>), Failure> {
        let page = open(tube, HISTORY).await?;
        let songs = library::songs(&page);
        let found: Vec<_> = songs.iter().filter(|it| it.id == *song).collect();
        let token = found
            .iter()
            .find_map(|song| song.marks.history_entry.clone());
        Ok((found.len(), token))
    };
    let (before, token) = count().await?;
    let token = token.ok_or("the entry cannot be removed")?;
    tube.forget_play(&token).await?;
    sooner_or_later(
        "the shorter history",
        async || Ok(count().await?.0 < before),
    )
    .await
}
