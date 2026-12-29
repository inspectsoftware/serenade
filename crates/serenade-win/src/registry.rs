use windows::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::Registry::{
            HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY,
            RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
        },
    },
    core::{HSTRING, Result},
};

/// A key of the user who runs this app.
#[derive(Clone, Copy, Debug)]
pub struct UserKey(pub &'static str);

impl UserKey {
    pub fn text(self, name: &str) -> Option<String> {
        let bytes = self.read(name, RRF_RT_REG_SZ)?;
        let (letters, _) = bytes.as_chunks::<2>();
        let letters = letters.iter().map(|pair| u16::from_le_bytes(*pair));
        let letters: Vec<_> = letters.take_while(|letter| *letter != 0).collect();
        String::from_utf16(&letters).ok()
    }

    pub fn number(self, name: &str) -> Option<u32> {
        let bytes = self.read(name, RRF_RT_REG_DWORD)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn bytes(self, name: &str) -> Option<Vec<u8>> {
        self.read(name, RRF_RT_REG_BINARY)
    }

    pub fn write_text(self, name: &str, text: &str) -> Result<()> {
        let letters = text.encode_utf16().chain([0]);
        let bytes: Vec<u8> = letters.flat_map(u16::to_le_bytes).collect();
        self.write(name, REG_SZ, &bytes)
    }

    pub fn forget(self, name: &str) -> Result<()> {
        let (key, name) = (HSTRING::from(self.0), HSTRING::from(name));
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            outcome => outcome.ok(),
        }
    }

    pub(crate) fn write(self, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) -> Result<()> {
        let (key, name) = (HSTRING::from(self.0), HSTRING::from(name));
        let (from, length) = (bytes.as_ptr().cast(), u32::try_from(bytes.len())?);
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, kind.0, Some(from), length) }.ok()
    }

    fn read(self, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
        let (key, name) = (HSTRING::from(self.0), HSTRING::from(name));
        let ask = |room: Option<*mut u8>, length: &mut u32| {
            let room = room.map(<*mut u8>::cast);
            let length = Some(&raw mut *length);
            unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, kind, None, room, length) }.ok()
        };
        let mut length = 0;
        ask(None, &mut length).ok()?;
        let mut bytes = vec![0; length as usize];
        ask(Some(bytes.as_mut_ptr()), &mut length).ok()?;
        bytes.truncate(length as usize);
        Some(bytes)
    }
}
