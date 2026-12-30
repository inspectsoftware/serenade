const NOT_IN_THE_NAME: [&str; 9] = [
    "feat", "ft.", "ft ", "with ", "official", "lyric", "audio", "video", "visuali",
];

const REMAKES: [&str; 21] = [
    "nightcore",
    "daycore",
    "sped",
    "slowed",
    "reverb",
    "cover",
    "covered",
    "live",
    "karaoke",
    "instrumental",
    "acoustic",
    "remix",
    "mashup",
    "8d",
    "loop",
    "hour",
    "reaction",
    "tutorial",
    "parody",
    "teaser",
    "trailer",
];
const LABEL_CHANNEL: &str = "vevo";

pub fn title(title: &str, artist: &str) -> String {
    let title = without_artist(title, artist);
    let mut name = String::new();
    let mut rest = title;
    while let Some(open) = rest.find(['(', '[']) {
        let Some(close) = rest[open..].find([')', ']']).map(|close| open + close) else {
            break;
        };
        let inside = rest[open + 1..close].trim_start().to_lowercase();
        if NOT_IN_THE_NAME.iter().any(|word| inside.starts_with(word)) {
            name.push_str(rest[..open].trim_end());
        } else {
            name.push_str(&rest[..=close]);
        }
        rest = &rest[close + 1..];
    }
    name.push_str(rest);
    let name = name.trim();
    if name.is_empty() { title } else { name }.to_owned()
}

fn without_artist<'a>(title: &'a str, artist: &str) -> &'a str {
    match title.split_once(" - ") {
        Some((before, after)) if are_same(before, artist) && !after.trim().is_empty() => {
            after.trim()
        }
        _ => title.trim(),
    }
}

pub fn are_alike(one: &str, other: &str) -> bool {
    let (one, other) = (letters(one), letters(other));
    !one.is_empty() && !other.is_empty() && (one.contains(&other) || other.contains(&one))
}

pub fn are_same(one: &str, other: &str) -> bool {
    letters(one) == letters(other)
}

/// Whether the title of a video says that it holds another version than the song.
pub fn remakes(title: &str, song_title: &str, artist: &str) -> bool {
    let known: Vec<_> = words(song_title).chain(words(artist)).collect();
    words(title).any(|word| REMAKES.contains(&word.as_str()) && !known.contains(&word))
}

/// Whether music by one is music by the other. YouTube names the channels of record labels
/// like "ArtistVEVO".
pub fn are_same_artist(one: &str, other: &str) -> bool {
    let (one, other) = (letters(one), letters(other));
    one.trim_end_matches(LABEL_CHANNEL) == other.trim_end_matches(LABEL_CHANNEL)
}

fn words(text: &str) -> impl Iterator<Item = String> {
    let words = text.split(|letter: char| !letter.is_alphanumeric());
    words.filter(|word| !word.is_empty()).map(str::to_lowercase)
}

fn letters(text: &str) -> String {
    let letters = text.chars().filter(|letter| letter.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_part_of_the_name_goes() {
        let name = |text| title(text, "Some Band");
        assert_eq!(name("One Song (feat. Other)"), "One Song");
        assert_eq!(name("One Song [Official Video]"), "One Song");
        assert_eq!(name("Some Band - One Song (Official Audio)"), "One Song");
        assert_eq!(name("One (Two) Song (Live)"), "One (Two) Song (Live)");
        assert_eq!(name("Another Band - One Song"), "Another Band - One Song");
        assert_eq!(name("(Official Video)"), "(Official Video)");
        assert_eq!(name("One (Song"), "One (Song");
    }

    #[test]
    fn other_versions_are_known_by_whole_words() {
        for other in [
            "「Nightcore」 One Song",
            "One Song (Live)",
            "One Song [sped up]",
            "One Song - 8D Audio",
        ] {
            assert!(remakes(other, "One Song", "Some Band"), "{other}");
        }
        for same in [
            "One Song (Alive)",
            "Some Band - One Song",
            "One Song Discover",
        ] {
            assert!(!remakes(same, "One Song", "Some Band"), "{same}");
        }
        assert!(!remakes("Live - One Song", "One Song", "Live"));
        assert!(!remakes(
            "One Song (LIVE) [Video]",
            "One Song (Live)",
            "Some Band"
        ));
        assert!(remakes(
            "One Song (Live Karaoke)",
            "One Song (Live)",
            "Some Band"
        ));
    }

    #[test]
    fn a_label_channel_belongs_to_its_artist() {
        assert!(are_same_artist("SomeBandVEVO", "Some Band"));
        assert!(are_same_artist("Some Band", "SomeBandVEVO"));
        assert!(!are_same_artist("Some Band Fans", "Some Band"));
        assert!(!are_same_artist("VEVO", "Some Band"));
    }

    #[test]
    fn small_differences_do_not_matter() {
        assert!(are_alike("Don’t Stop", "Don't stop!"));
        assert!(are_alike("One Song - Remastered", "One Song"));
        assert!(are_alike("うっせぇわ (Usseewa)", "うっせぇわ"));
        assert!(!are_alike("One Song", "Two Songs"));
        assert!(!are_alike("???", "!!!"));
    }
}
