use windows::{
    Win32::Globalization::{GEO_FRIENDLYNAME, GetGeoInfoEx},
    core::HSTRING,
};

pub fn country_name(code: &str) -> Option<String> {
    let code = HSTRING::from(code);
    let length = unsafe { GetGeoInfoEx(&code, GEO_FRIENDLYNAME, None) };
    let mut name = vec![0; usize::try_from(length).ok()?];
    let written = unsafe { GetGeoInfoEx(&code, GEO_FRIENDLYNAME, Some(&mut name)) };
    let letters = usize::try_from(written).ok()?.checked_sub(1)?;
    String::from_utf16(&name[..letters]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_knows_countries_by_their_two_letters() {
        assert!(country_name("DE").is_some_and(|name| name.len() > 2));
        assert_ne!(country_name("DE"), country_name("JP"));
        assert_eq!(country_name("ZZ"), None);
        assert_eq!(country_name(""), None);
    }
}
