use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

pub fn use_com_on_this_thread() -> windows::core::Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_twice_is_fine() {
        assert!(use_com_on_this_thread().is_ok());
        assert!(use_com_on_this_thread().is_ok());
    }
}
