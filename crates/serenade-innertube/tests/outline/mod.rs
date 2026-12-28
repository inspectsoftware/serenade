use std::fmt::Write;

use serenade_core::catalogue::{
    Collection, Continuation, Found, Header, Item, Named, Page, PageLink, Shelf, Song, Suggestions,
    UpNext,
};

pub fn page(page: &Page) -> String {
    let mut lines = Lines::default();
    if let Some(it) = &page.header {
        lines.header(it);
    }
    let chips: Vec<_> = page.chips.iter().map(|chip| chip.title.as_str()).collect();
    lines.some("chips", (!chips.is_empty()).then(|| chips.join(", ")));
    let countries = (!page.countries.is_empty()).then(|| page.countries.join(" "));
    lines.some("countries", countries);
    lines.rest(&page.shelves, &page.next, &page.skipped);
    lines.0
}

pub fn found(found: &Found) -> String {
    let mut lines = Lines::default();
    lines.some("corrected", found.corrected.as_ref());
    if let Some(best) = &found.best {
        lines.add(0, format!("best: {}", item(best)));
    }
    lines.rest(&found.shelves, &found.next, &found.skipped);
    lines.0
}

pub fn suggestions(suggestions: &Suggestions) -> String {
    let mut lines = Lines::default();
    for text in &suggestions.texts {
        lines.add(0, format!("text: {text}"));
    }
    for it in &suggestions.items {
        lines.add(0, item(it));
    }
    lines.0
}

pub fn up_next(up_next: &UpNext) -> String {
    let mut lines = Lines::default();
    for (at, it) in up_next.songs.iter().enumerate() {
        let mark = if at == up_next.current { "> " } else { "  " };
        lines.add(0, format!("{mark}{}", song(it)));
    }
    lines.some("lyrics", up_next.lyrics.as_ref());
    lines.some("related", up_next.related.as_ref());
    lines.end(&up_next.next, &up_next.skipped);
    lines.0
}

#[derive(Default)]
struct Lines(String);

impl Lines {
    fn add(&mut self, depth: usize, line: impl AsRef<str>) {
        writeln!(self.0, "{}{}", "  ".repeat(depth), line.as_ref()).unwrap();
    }

    fn some(&mut self, name: &str, value: Option<impl ToString>) {
        if let Some(value) = value {
            self.add(0, format!("{name}: {}", value.to_string()));
        }
    }

    fn header(&mut self, header: &Header) {
        self.add(0, format!("title: {}", header.title));
        self.some("by", (!header.by.is_empty()).then(|| names(&header.by)));
        let notes = (!header.notes.is_empty()).then(|| header.notes.join(" | "));
        self.some("notes", notes);
        self.some("description", header.description.as_ref());
        self.some("cover", header.cover.as_ref().map(|_| "yes"));
        self.some("explicit", header.explicit.then_some("yes"));
        self.some("plays", header.plays.as_ref());
        self.some("radio", header.radio.as_ref());
    }

    fn rest(&mut self, shelves: &[Shelf], next: &Option<Continuation>, skipped: &[String]) {
        for shelf in shelves {
            let title = shelf.title.as_deref().unwrap_or("(no title)");
            let more = shelf.more.as_ref().map(link).unwrap_or_default();
            self.add(0, format!("# {title} {more}").trim_end());
            for it in &shelf.items {
                self.add(1, item(it));
            }
            if shelf.next.is_some() {
                self.add(1, "... more");
            }
        }
        self.end(next, skipped);
    }

    fn end(&mut self, next: &Option<Continuation>, skipped: &[String]) {
        self.some("next", next.as_ref().map(|_| "yes"));
        self.some("skipped", (!skipped.is_empty()).then(|| skipped.join(", ")));
    }
}

fn link(link: &PageLink) -> String {
    let params = link.params.as_ref().map_or("", |_| " +params");
    format!("[{}{params}]", link.id)
}

fn names(names: &[Named]) -> String {
    let one = |it: &Named| match &it.page {
        Some(page) => format!("{} [{page}]", it.name),
        None => it.name.clone(),
    };
    names.iter().map(one).collect::<Vec<_>>().join(", ")
}

fn item(item: &Item) -> String {
    match item {
        Item::Song(it) => song(it),
        Item::Collection(it) => collection(it),
        Item::Category(it) => format!("category {} {}", it.title, link(&it.link)),
    }
}

fn song(song: &Song) -> String {
    let mut line = format!("{:?} {} \"{}\"", song.kind, song.id, song.title);
    if !song.artists.is_empty() {
        write!(line, " by {}", names(&song.artists)).unwrap();
    }
    if let Some(album) = &song.album {
        write!(line, " on {}", names(std::slice::from_ref(album))).unwrap();
    }
    if let Some(duration) = song.duration {
        write!(line, " {}s", duration.as_secs()).unwrap();
    }
    let counterpart = song.counterpart.as_ref().map(|id| format!("also {id}"));
    let parts = [
        song.note.as_ref().map(|note| format!("({note})")),
        song.explicit.then(|| "explicit".to_owned()),
        song.cover.is_none().then(|| "NO COVER".to_owned()),
        (!song.playable).then(|| "NOT PLAYABLE".to_owned()),
        counterpart,
    ];
    for part in parts.into_iter().flatten() {
        write!(line, " {part}").unwrap();
    }
    line
}

fn collection(it: &Collection) -> String {
    let mut line = format!("{:?} \"{}\" {}", it.kind, it.title, link(&it.link));
    let parts = [
        it.note.as_ref().map(|note| format!("({note})")),
        it.explicit.then(|| "explicit".to_owned()),
        it.cover.is_none().then(|| "NO COVER".to_owned()),
        it.plays.as_ref().map(|list| format!("plays {list}")),
    ];
    for part in parts.into_iter().flatten() {
        write!(line, " {part}").unwrap();
    }
    line
}
