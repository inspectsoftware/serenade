use std::{ffi::c_void, fmt::Write as _, path::Path, thread};

use sha2::{Digest, Sha256};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
            INVALID_HANDLE_VALUE, LocalFree, WIN32_ERROR,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile,
            WriteFile,
        },
        System::{
            Pipes::{
                CallNamedPipeW, ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
    },
    core::{Error, HRESULT, HSTRING, PWSTR, Result},
};

const LONGEST_MESSAGE: u32 = 16 * 1024;
const WAIT_FOR_ANSWER_MS: u32 = 2_000;
const TAKEN: &[u8] = &[1];
const REFUSED: &[u8] = &[0];

/// The name of one running app: one per Windows user and data folder.
#[derive(Clone, Debug)]
pub struct InstanceName(HSTRING);

/// The only running app of this name. Others can send it messages.
pub struct Instance(Pipe);

struct Pipe(HANDLE);

unsafe impl Send for Pipe {}

impl InstanceName {
    pub fn new(app: &str, data: &Path) -> Result<Self> {
        let folder = data.canonicalize().unwrap_or_else(|_| data.to_owned());
        let folder = folder.to_string_lossy().to_lowercase();
        let hash = Sha256::digest(folder.as_bytes());
        let hash = hash.iter().take(8).fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        });
        let name = format!(r"\\.\pipe\{app}-{}-{hash}", user()?);
        Ok(Self(name.into()))
    }

    /// Gives a message to the running app of this name. The answer is whether it was taken;
    /// an app that is just ending takes none. `None`: no app of this name runs.
    pub fn tell(&self, message: &str) -> Result<Option<bool>> {
        let mut answer = [0_u8];
        let mut read = 0;
        let asked = unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            CallNamedPipeW(
                &self.0,
                Some(message.as_ptr().cast()),
                u32::try_from(message.len())?,
                Some(answer.as_mut_ptr().cast()),
                1,
                &mut read,
                WAIT_FOR_ANSWER_MS,
            )
        };
        match asked.ok() {
            Ok(()) => Ok(Some(read == 1 && answer == TAKEN)),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl Instance {
    /// Fails while another app has this name.
    pub fn claim(name: &InstanceName) -> Result<Self> {
        let only_this_user = format!("D:P(A;;GA;;;{})S:(ML;;NW;;;ME)", user()?);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let pipe = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(only_this_user),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let pipe = CreateNamedPipeW(
                &name.0,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                LONGEST_MESSAGE,
                LONGEST_MESSAGE,
                0,
                Some(&raw const security),
            );
            let failed = (pipe == INVALID_HANDLE_VALUE).then(Error::from_thread);
            LocalFree(Some(HLOCAL(descriptor.0)));
            failed.map_or(Ok(pipe), Err)?
        };
        Ok(Self(Pipe(pipe)))
    }

    /// Hears messages until the app ends. The answer of `take` tells the sender whether this
    /// app still acts on its message.
    pub fn listen(self, take: impl Fn(String) -> bool + Send + 'static) {
        thread::spawn(move || while self.0.hear(&take).is_ok() {});
    }
}

impl Pipe {
    fn hear(&self, take: &impl Fn(String) -> bool) -> Result<()> {
        let came = unsafe { ConnectNamedPipe(self.0, None) };
        if let Err(error) = came {
            let is_one_of = |known: WIN32_ERROR| error.code() == HRESULT::from_win32(known.0);
            if is_one_of(ERROR_NO_DATA) {
                return unsafe { DisconnectNamedPipe(self.0) };
            }
            if !is_one_of(ERROR_PIPE_CONNECTED) {
                return Err(error);
            }
        }
        let mut message = vec![0; LONGEST_MESSAGE as usize];
        let mut length = 0;
        unsafe {
            if ReadFile(self.0, Some(&mut message), Some(&mut length), None).is_ok() {
                message.truncate(length as usize);
                let was_taken = String::from_utf8(message).is_ok_and(take);
                let answer = if was_taken { TAKEN } else { REFUSED };
                if WriteFile(self.0, Some(answer), None, None).is_ok() {
                    let _ = FlushFileBuffers(self.0);
                }
            }
            DisconnectNamedPipe(self.0)
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn user() -> Result<String> {
    let mut token = HANDLE::default();
    let mut needed = 0;
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        let mut about = vec![0_u64; (needed as usize).div_ceil(size_of::<u64>())];
        let room: *mut c_void = about.as_mut_ptr().cast();
        let asked = GetTokenInformation(token, TokenUser, Some(room), needed, &mut needed);
        let _ = CloseHandle(token);
        asked?;
        let sid = (*room.cast::<TOKEN_USER>()).User.Sid;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut text)?;
        let user = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(user?)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };

    use super::*;

    fn name(folder: &str) -> InstanceName {
        InstanceName::new("serenade-test", Path::new(folder)).unwrap()
    }

    #[test]
    fn a_second_start_reaches_the_first_one() {
        let name = name("a second start");
        assert_eq!(name.tell("nobody there").unwrap(), None);
        let instance = Instance::claim(&name).unwrap();
        assert!(Instance::claim(&name).is_err());
        let (tell, told) = mpsc::channel();
        let is_ending = Arc::new(AtomicBool::new(false));
        instance.listen({
            let is_ending = is_ending.clone();
            move |message| !is_ending.load(Ordering::Relaxed) && tell.send(message).is_ok()
        });
        for message in ["show", "open https://music.youtube.com/watch?v=ä"] {
            assert_eq!(name.tell(message).unwrap(), Some(true));
            assert_eq!(told.recv().unwrap(), message);
        }
        is_ending.store(true, Ordering::Relaxed);
        assert_eq!(name.tell("too late").unwrap(), Some(false));
        assert!(told.try_recv().is_err());
    }

    #[test]
    fn a_name_is_free_again_after_its_app() {
        let name = name("free again");
        drop(Instance::claim(&name).unwrap());
        assert!(Instance::claim(&name).is_ok());
    }

    #[test]
    fn data_folders_have_their_own_names() {
        let one = name("folder one");
        let _instance = Instance::claim(&one).unwrap();
        assert!(Instance::claim(&name("folder two")).is_ok());
        assert!(Instance::claim(&name("FOLDER ONE")).is_err());
        let text = one.0.to_string();
        assert!(text.starts_with(r"\\.\pipe\serenade-test-S-1-5-"), "{text}");
    }

    #[test]
    fn a_sender_that_hangs_up_does_no_harm() {
        let name = name("hangs up");
        let (tell, told) = mpsc::channel();
        Instance::claim(&name)
            .unwrap()
            .listen(move |message| tell.send(message).is_ok());
        drop(
            std::fs::File::options()
                .write(true)
                .open(name.0.to_string()),
        );
        let end = Instant::now() + Duration::from_secs(5);
        while name.tell("show").ok().flatten() != Some(true) {
            assert!(Instant::now() < end, "the app does not listen any more");
        }
        assert_eq!(told.recv().unwrap(), "show");
    }
}
