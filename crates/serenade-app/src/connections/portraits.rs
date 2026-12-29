use std::collections::HashMap;

use gpui_kit::{Context, Task};
use serenade_core::{
    PageId,
    broadcast::Portrait,
    catalogue::{Cover, PageLink, Song},
};

use super::Connections;
use crate::desk::Desk;

/// The pictures of the artists that played, each asked for once.
#[derive(Default)]
pub struct Portraits {
    known: HashMap<PageId, Option<Cover>>,
    asked: Option<(PageId, Task<()>)>,
}

impl Portraits {
    pub fn of(&self, song: &Song) -> Option<Portrait> {
        let (name, page) = first_artist(song)?;
        let picture = self.known.get(page)?.clone()?;
        let name = name.to_owned();
        Some(Portrait { name, picture })
    }

    pub fn ask(&mut self, song: &Song, cx: &mut Context<Connections>) {
        let Some((_, page)) = first_artist(song) else {
            return;
        };
        let is_asked = self.asked.as_ref().is_some_and(|(asked, _)| asked == page);
        if is_asked || self.known.contains_key(page) {
            return;
        }
        let link = PageLink {
            id: page.clone(),
            params: None,
        };
        let answer = Desk::of(cx).catalogue.page(&link);
        let task = cx.spawn(async move |connections, cx| {
            let Ok(page) = answer.await else {
                return;
            };
            let picture = page.header.and_then(|header| header.cover);
            let _ = connections.update(cx, |connections, cx| {
                connections.portraits.known.insert(link.id, picture);
                connections.look(cx);
            });
        });
        self.asked = Some((page.clone(), task));
    }
}

fn first_artist(song: &Song) -> Option<(&str, &PageId)> {
    song.artists.iter().find_map(|artist| {
        let page = artist.page.as_ref().filter(|page| page.is_artist())?;
        Some((artist.name.as_str(), page))
    })
}
