use std::{
    borrow::Cow,
    sync::{Arc, LazyLock, PoisonError, RwLock},
    time::Duration,
};

use fluent_bundle::{FluentArgs, FluentResource, FluentValue, concurrent::FluentBundle};
use gpui_kit::SharedString;
use unic_langid::LanguageIdentifier;

include!(concat!(env!("OUT_DIR"), "/texts.rs"));

const ENGLISH: &str = include_str!("../../../assets/locales/en/main.ftl");
const SECONDS_IN_HOUR: u64 = 3600;

type Texts = FluentBundle<FluentResource>;

static CHOSEN: LazyLock<RwLock<Arc<Texts>>> = LazyLock::new(|| RwLock::new(english().into()));

fn english() -> Texts {
    read("en", ENGLISH)
}

fn read(language: &str, source: &str) -> Texts {
    let language: LanguageIdentifier = language.parse().unwrap_or_default();
    let texts = FluentResource::try_new(source.to_owned()).unwrap_or_else(|(good, errors)| {
        tracing::warn!(?errors, "some texts are not readable");
        good
    });
    let mut bundle = FluentBundle::new_concurrent(vec![language]);
    bundle.set_use_isolating(false);
    if let Err(errors) = bundle.add_resource(texts) {
        tracing::warn!(?errors, "some texts have the same name");
    }
    bundle
}

fn say<const COUNT: usize>(
    id: &'static str,
    values: [(&'static str, FluentValue<'static>); COUNT],
) -> SharedString {
    let chosen = CHOSEN
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    say_in(&chosen, id, FluentArgs::from_iter(values))
}

fn say_in(chosen: &Texts, id: &'static str, values: FluentArgs) -> SharedString {
    match write(chosen, id, &values) {
        Some(text) => text,
        None => {
            static ALWAYS_THERE: LazyLock<Texts> = LazyLock::new(english);
            write(&ALWAYS_THERE, id, &values).unwrap_or_else(|| id.into())
        }
    }
}

fn write(texts: &Texts, id: &str, values: &FluentArgs) -> Option<SharedString> {
    let pattern = texts.get_message(id)?.value()?;
    let mut errors = Vec::new();
    let text = texts.format_pattern(pattern, Some(values), &mut errors);
    errors.is_empty().then(|| match text {
        Cow::Borrowed(text) => SharedString::from(text.to_owned()),
        Cow::Owned(text) => text.into(),
    })
}

pub fn clock(time: Duration) -> SharedString {
    let seconds = time.as_secs();
    let (hours, rest) = (seconds / SECONDS_IN_HOUR, seconds % SECONDS_IN_HOUR);
    let (minutes, seconds) = (rest / 60, rest % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}").into()
    } else {
        format!("{minutes}:{seconds:02}").into()
    }
}

#[cfg(any(test, feature = "workbench"))]
pub fn use_long_test_language() {
    let mut texts = english();
    texts.set_transform(Some(longer_with_accents));
    *CHOSEN.write().unwrap_or_else(PoisonError::into_inner) = texts.into();
}

#[cfg(any(test, feature = "workbench"))]
fn longer_with_accents(text: &str) -> Cow<'_, str> {
    const ACCENTS: [(char, char); 10] = [
        ('a', 'á'),
        ('c', 'ç'),
        ('e', 'ë'),
        ('g', 'ğ'),
        ('i', 'ï'),
        ('n', 'ñ'),
        ('o', 'ö'),
        ('s', 'š'),
        ('u', 'ü'),
        ('y', 'ÿ'),
    ];
    let accented = text.chars().flat_map(|letter| {
        let accent = ACCENTS.iter().find(|(plain, _)| *plain == letter);
        let again = matches!(letter, 'a' | 'e' | 'i' | 'o' | 'u' | 'n' | 's').then_some(letter);
        [Some(accent.map_or(letter, |(_, accent)| *accent)), again]
    });
    accented.flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_broken_text_falls_back_to_english() {
        let german = read("de", "queue-title = Warteschlange\nsongs = { $x }\n");
        let say = |id, count: i32| say_in(&german, id, FluentArgs::from_iter([("count", count)]));
        assert_eq!(say("queue-title", 0), "Warteschlange");
        assert_eq!(say("home", 0), "Home");
        assert_eq!(say("songs", 2), "2 songs");
        assert_eq!(say("nowhere", 0), "nowhere");
    }

    #[test]
    fn numbers_choose_the_right_form() {
        assert_eq!(songs(1), "1 song");
        assert_eq!(songs(0), "0 songs");
    }

    #[test]
    fn times_show_hours_only_when_needed() {
        let clock = |seconds| clock(Duration::from_secs(seconds));
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(185), "3:05");
        assert_eq!(clock(3723), "1:02:03");
    }

    #[test]
    fn the_test_language_is_two_fifths_longer() {
        let plain = "Search songs, albums and artists";
        let longer = longer_with_accents(plain);
        assert!(longer.chars().count() * 5 >= plain.chars().count() * 7);
    }
}
