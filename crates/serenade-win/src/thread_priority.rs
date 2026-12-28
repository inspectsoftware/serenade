use std::marker::PhantomData;

use windows::{
    Win32::{
        Foundation::HANDLE,
        System::Threading::{AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW},
    },
    core::w,
};

pub struct ProAudio {
    task: HANDLE,
    only_on_this_thread: PhantomData<*const ()>,
}

impl ProAudio {
    pub fn for_this_thread() -> windows::core::Result<Self> {
        let mut index = 0;
        let task = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index)? };
        Ok(Self {
            task,
            only_on_this_thread: PhantomData,
        })
    }
}

impl Drop for ProAudio {
    fn drop(&mut self) {
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.task) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "servers leave the Multimedia Class Scheduler off"]
    fn a_thread_can_become_a_sound_thread() {
        assert!(ProAudio::for_this_thread().is_ok());
    }
}
