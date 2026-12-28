use windows::{
    UI::ViewManagement::UISettings,
    Win32::{
        Graphics::Gdi::{
            COLOR_BTNFACE, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
            GetSysColor, SYS_COLOR_INDEX,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{
                SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
            },
        },
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContrastColours {
    pub ground: [u8; 3],
    pub raised: [u8; 3],
    pub text: [u8; 3],
    pub accent: [u8; 3],
    pub on_accent: [u8; 3],
}

pub fn contrast_colours() -> Option<ContrastColours> {
    is_high_contrast().then(|| ContrastColours {
        ground: system_colour(COLOR_WINDOW),
        raised: system_colour(COLOR_BTNFACE),
        text: system_colour(COLOR_WINDOWTEXT),
        accent: system_colour(COLOR_HIGHLIGHT),
        on_accent: system_colour(COLOR_HIGHLIGHTTEXT),
    })
}

pub fn text_scale() -> f64 {
    let scale = UISettings::new().and_then(|settings| settings.TextScaleFactor());
    scale.unwrap_or(1.0)
}

fn is_high_contrast() -> bool {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut contrast = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    asked.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn system_colour(index: SYS_COLOR_INDEX) -> [u8; 3] {
    let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    [red, green, blue]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tells_a_text_size_between_one_and_two_and_a_quarter() {
        assert!((1.0..=2.25).contains(&text_scale()));
    }

    #[test]
    fn colours_come_as_red_green_blue() {
        assert_eq!(contrast_colours().is_some(), is_high_contrast());
        assert_eq!(system_colour(SYS_COLOR_INDEX(-1)), [0, 0, 0]);
    }
}
