const NOT_IN_THE_NAME: [&str; 9] = [
    "feat", "ft.", "ft ", "with ", "official", "lyric", "audio", "video", "visuali",
];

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
    fn small_differences_do_not_matter() {
        assert!(are_alike("Don’t Stop", "Don't stop!"));
        assert!(are_alike("One Song - Remastered", "One Song"));
        assert!(are_alike("うっせぇわ (Usseewa)", "うっせぇわ"));
        assert!(!are_alike("One Song", "Two Songs"));
        assert!(!are_alike("???", "!!!"));
    }
}
