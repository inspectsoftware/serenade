use std::{ptr, slice};

use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    core::{PCWSTR, Result},
};

pub fn protect(secret: &[u8]) -> Result<Vec<u8>> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input(secret)?,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

pub fn unprotect(protected: &[u8]) -> Result<Vec<u8>> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input(protected)?,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

fn input(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    let length = blob.cbData as usize;
    let bytes = unsafe { slice::from_raw_parts(blob.pbData, length) }.to_vec();
    unsafe {
        ptr::write_bytes(blob.pbData, 0, length);
        LocalFree(Some(HLOCAL(blob.pbData.cast())));
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_untouched_data_can_be_read_again() {
        let secret = b"a key for songs";
        let mut protected = protect(secret).unwrap();
        assert!(!protected.windows(secret.len()).any(|part| part == secret));
        assert_eq!(unprotect(&protected).unwrap(), secret);
        let middle = protected.len() / 2;
        protected[middle] ^= 1;
        assert!(unprotect(&protected).is_err());
        assert!(unprotect(b"").is_err());
    }
}
