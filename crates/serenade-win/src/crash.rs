use std::{
    ffi::c_void,
    io,
    sync::{
        Mutex, OnceLock, PoisonError,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::HMODULE,
        System::{
            Diagnostics::Debug::{
                EXCEPTION_POINTERS, RtlCaptureStackBackTrace, SetUnhandledExceptionFilter,
            },
            ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags},
            LibraryLoader::{
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
                GetModuleHandleExW,
            },
            SystemInformation::OSVERSIONINFOW,
            Threading::{GetCurrentProcess, TerminateProcess},
        },
        UI::WindowsAndMessaging::{
            IDYES, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_YESNO,
            MESSAGEBOX_STYLE, MessageBoxW,
        },
    },
    core::{HSTRING, PCWSTR},
};

const MOST_ENTRIES: usize = 62;
const LONGEST_PATH: usize = 1024;
const LONGEST_REPORT: Duration = Duration::from_secs(3);
const END_THE_PROCESS: i32 = 1;

static WATCH: OnceLock<Watch> = OnceLock::new();

/// A place in a program or library, as `name.dll+0x1234`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodePlace {
    pub module: String,
    pub offset: usize,
}

/// A crash outside of Rust, such as an access to memory that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCrash {
    pub code: u32,
    pub place: Option<CodePlace>,
}

struct Watch {
    crashes: SyncSender<(u32, usize)>,
    written: Mutex<Receiver<()>>,
}

/// Calls `tell` on a thread of its own before Windows ends the process, and keeps memory out of
/// the reports that Windows makes itself. Only the first call counts.
pub fn watch_for_crashes(mut tell: impl FnMut(NativeCrash) + Send + 'static) -> io::Result<()> {
    let (crashes, crashed) = sync_channel::<(u32, usize)>(1);
    let (done, written) = sync_channel(1);
    let watch = Watch {
        crashes,
        written: Mutex::new(written),
    };
    if WATCH.set(watch).is_err() {
        return Ok(());
    }
    thread::Builder::new()
        .name("serenade-crash".to_owned())
        .spawn(move || {
            for (code, address) in crashed {
                let place = place_of(address);
                tell(NativeCrash { code, place });
                let _ = done.send(());
            }
        })?;
    unsafe {
        let _ = WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP);
        SetUnhandledExceptionFilter(Some(before_the_end));
    }
    Ok(())
}

unsafe extern "system" fn before_the_end(crash: *const EXCEPTION_POINTERS) -> i32 {
    let record = unsafe {
        crash
            .as_ref()
            .and_then(|crash| crash.ExceptionRecord.as_ref())
    };
    if let (Some(record), Some(watch)) = (record, WATCH.get()) {
        let crash = (
            record.ExceptionCode.0 as u32,
            record.ExceptionAddress as usize,
        );
        if watch.crashes.try_send(crash).is_ok() {
            let written = watch.written.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = written.recv_timeout(LONGEST_REPORT);
        }
    }
    END_THE_PROCESS
}

/// Ends this process at once, without Windows' own crash report.
pub fn end_now(code: u32) -> ! {
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), code) };
    std::process::abort()
}

/// The calls that lead to here, newest first.
pub fn stack() -> Vec<CodePlace> {
    let mut entries = [std::ptr::null_mut(); MOST_ENTRIES];
    let count = unsafe { RtlCaptureStackBackTrace(1, &mut entries, None) };
    let entries = entries.iter().take(usize::from(count));
    entries
        .filter_map(|entry| place_of(*entry as usize))
        .collect()
}

fn place_of(address: usize) -> Option<CodePlace> {
    let mut module = HMODULE::default();
    let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let mut path = [0; LONGEST_PATH];
    let length = unsafe {
        GetModuleHandleExW(how, PCWSTR(address as *const u16), &raw mut module).ok()?;
        GetModuleFileNameW(Some(module), &mut path)
    };
    let path = String::from_utf16_lossy(&path[..length as usize]);
    let name = path.rsplit('\\').next().unwrap_or_default();
    Some(CodePlace {
        module: name.to_owned(),
        offset: address - module.0 as *const c_void as usize,
    })
}

/// Such as `10.0.19045`.
pub fn windows_version() -> String {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let _ = unsafe { RtlGetVersion(&raw mut version) };
    let OSVERSIONINFOW {
        dwMajorVersion: major,
        dwMinorVersion: minor,
        dwBuildNumber: build,
        ..
    } = version;
    format!("{major}.{minor}.{build}")
}

/// Asks in a plain window of Windows, for when the app has none of its own.
pub fn ask(title: &str, question: &str) -> bool {
    show(title, question, MB_YESNO | MB_ICONWARNING) == IDYES.0
}

/// Says something in a plain window of Windows, for when the app has none of its own.
pub fn tell(title: &str, text: &str) {
    show(title, text, MB_OK | MB_ICONERROR);
}

fn show(title: &str, text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    let (title, text) = (HSTRING::from(title), HSTRING::from(text));
    unsafe { MessageBoxW(None, &text, &title, style | MB_SETFOREGROUND) }.0
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process::Command};

    use windows::Win32::System::Diagnostics::Debug::RaiseException;

    use super::*;

    const REPORT: &str = "SERENADE_TEST_CRASH_REPORT";
    const CODE: u32 = 0xE05E_1234;

    #[test]
    #[ignore = "ends the process; the next test runs it in one of its own"]
    fn crashes() {
        let report = env::var(REPORT).unwrap();
        watch_for_crashes(move |crash| fs::write(&report, format!("{crash:?}")).unwrap()).unwrap();
        unsafe { RaiseException(CODE, 0, None) };
    }

    #[test]
    fn a_crash_is_told_before_the_process_ends() {
        let folder = env::temp_dir().join(format!("serenade-crash-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let report = folder.join("report.txt");
        let ended = Command::new(env::current_exe().unwrap())
            .args(["--exact", "crash::tests::crashes", "--ignored"])
            .env(REPORT, &report)
            .output()
            .unwrap();
        let told = fs::read_to_string(&report).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(ended.status.code(), Some(CODE as i32));
        assert!(told.contains(&CODE.to_string()), "{told}");
        assert!(told.to_lowercase().contains("kernelbase.dll"), "{told}");
    }

    #[test]
    fn the_stack_begins_in_this_program() {
        let program = env::current_exe().unwrap();
        let program = program.file_name().unwrap().to_string_lossy();
        let first = stack().remove(0);
        assert_eq!(first.module.to_lowercase(), program.to_lowercase());
        assert!(first.offset > 0);
    }

    #[test]
    fn windows_tells_its_version() {
        let version = windows_version();
        assert!(version.starts_with("10.0."), "{version}");
    }
}
