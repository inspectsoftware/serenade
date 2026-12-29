use std::{
    arch::x86_64::_rdtsc,
    os::windows::io::RawHandle,
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HANDLE, POINT},
        System::{
            ProcessStatus::{
                K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
            },
            Threading::{GR_GDIOBJECTS, GetGuiResources, GetProcessHandleCount},
            WindowsProgramming::QueryProcessCycleTime,
        },
        UI::WindowsAndMessaging::{GetCursorPos, GetWindowThreadProcessId, WindowFromPoint},
    },
    core::Result,
};

/// What a process uses, or has used since it began.
#[derive(Clone, Copy, Debug)]
pub struct ProcessUse {
    pub cycles: u64,
    pub private_bytes: u64,
    pub handles: u32,
    pub drawing_objects: u32,
}

impl ProcessUse {
    pub fn of(process: RawHandle) -> Result<Self> {
        let process = HANDLE(process);
        let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
        let (mut cycles, mut handles) = (0, 0);
        let size = size_of_val(&memory) as u32;
        let place = (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>();
        unsafe {
            QueryProcessCycleTime(process, &raw mut cycles)?;
            K32GetProcessMemoryInfo(process, place, size).ok()?;
            GetProcessHandleCount(process, &raw mut handles)?;
        }
        Ok(Self {
            cycles,
            private_bytes: memory.PrivateUsage as u64,
            handles,
            drawing_objects: unsafe { GetGuiResources(process, GR_GDIOBJECTS) },
        })
    }
}

/// How many cycles one busy core counts in a second.
pub fn cycles_per_second() -> f64 {
    let counted = || (unsafe { _rdtsc() }, Instant::now());
    let (before, began) = counted();
    thread::sleep(Duration::from_millis(200));
    let (after, ended) = counted();
    (after - before) as f64 / (ended - began).as_secs_f64()
}

/// Whether the mouse points at a window of this process.
pub fn mouse_is_over(process: u32) -> bool {
    let mut place = POINT::default();
    let mut owner = 0;
    unsafe {
        if GetCursorPos(&raw mut place).is_err() {
            return false;
        }
        GetWindowThreadProcessId(WindowFromPoint(place), Some(&raw mut owner));
    }
    owner == process
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;

    use windows::Win32::System::Threading::GetCurrentProcess;

    use super::*;

    #[test]
    fn work_and_memory_are_counted() {
        let this_process = || ProcessUse::of(unsafe { GetCurrentProcess() }.0).unwrap();
        let (before, began) = (this_process(), Instant::now());
        let kept = black_box(vec![1_u8; 32 << 20]);
        while began.elapsed() < Duration::from_millis(100) {
            black_box(began);
        }
        let after = this_process();
        let busy = (after.cycles - before.cycles) as f64 / cycles_per_second();
        assert!(busy > 0.03, "{busy}");
        assert!(after.private_bytes - before.private_bytes >= kept.len() as u64 / 2);
        assert!(after.handles > 0);
    }
}
