use std::{
    fs, thread,
    time::{Duration, Instant},
};

use serenade_store::Folders;
use serenade_win::{Instance, InstanceName};
use tokio::sync::mpsc::UnboundedSender;

use super::Request;

const APP: &str = "serenade";
pub const IN_TRAY: &str = "--tray";
const QUIT: &str = "--quit";
const OPEN: &str = "open ";
const SHOW: &str = "show";
const STAY: &str = "stay";
const END: &str = "end";
const BEFORE_ASKING_AGAIN: Duration = Duration::from_millis(100);
const LONGEST_WAIT: Duration = Duration::from_secs(15);

/// What a start of the app is for. A second start tells it to the first one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Show,
    StayInTray,
    Open(String),
    /// The installer asks a running app to make room.
    Quit,
}

#[derive(Debug, thiserror::Error)]
#[error("another start of the app neither answers nor ends")]
struct FirstHangs;

impl Call {
    pub fn read(arguments: impl IntoIterator<Item = String>) -> Self {
        let mut call = Self::Show;
        for argument in arguments {
            if argument == IN_TRAY {
                call = Self::StayInTray;
            } else if argument == QUIT {
                return Self::Quit;
            } else if !argument.starts_with('-') {
                return Self::Open(argument);
            }
        }
        call
    }

    pub fn request(self) -> Option<Request> {
        match self {
            Self::Show => Some(Request::Show),
            Self::StayInTray => None,
            Self::Open(address) => Some(Request::Open(address)),
            Self::Quit => Some(Request::Quit),
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Show => SHOW.to_owned(),
            Self::StayInTray => STAY.to_owned(),
            Self::Open(address) => format!("{OPEN}{address}"),
            Self::Quit => END.to_owned(),
        }
    }

    fn heard(message: &str) -> Option<Self> {
        match message {
            SHOW => Some(Self::Show),
            STAY => Some(Self::StayInTray),
            END => Some(Self::Quit),
            _ => Some(Self::Open(message.strip_prefix(OPEN)?.to_owned())),
        }
    }
}

/// Makes this the only running app for these folders, or gives its call to the one that runs.
pub fn first_or_told(
    folders: &Folders,
    call: &Call,
    tell: UnboundedSender<Request>,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    if *call == Call::Quit {
        let _ = InstanceName::new(APP, folders.data())?.tell(&call.message());
        return Ok(false);
    }
    fs::create_dir_all(folders.data())?;
    let name = InstanceName::new(APP, folders.data())?;
    let give_up = Instant::now() + LONGEST_WAIT;
    loop {
        if let Ok(instance) = Instance::claim(&name) {
            instance.listen(move |message| match Call::heard(&message) {
                Some(call) => call
                    .request()
                    .is_none_or(|request| tell.send(request).is_ok()),
                None => false,
            });
            return Ok(true);
        }
        if name
            .tell(&call.message())
            .is_ok_and(|taken| taken == Some(true))
        {
            return Ok(false);
        }
        if Instant::now() > give_up {
            return Err(FirstHangs.into());
        }
        thread::sleep(BEFORE_ASKING_AGAIN);
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    fn read(arguments: &[&str]) -> Call {
        Call::read(arguments.iter().map(|&argument| argument.to_owned()))
    }

    #[test]
    fn arguments_say_what_a_start_is_for() {
        let link = "https://music.youtube.com/watch?v=aaaaaaaaaaa";
        assert_eq!(read(&[]), Call::Show);
        assert_eq!(read(&["--tray"]), Call::StayInTray);
        assert_eq!(read(&["--tray", link]), Call::Open(link.to_owned()));
        assert_eq!(read(&["--later"]), Call::Show);
        assert_eq!(read(&["--quit"]), Call::Quit);
        let open = Call::Open(link.to_owned());
        for call in [Call::Show, Call::StayInTray, open, Call::Quit] {
            assert_eq!(Call::heard(&call.message()), Some(call));
        }
        assert_eq!(Call::heard("dance"), None);
    }

    #[test]
    fn a_second_start_gives_its_call_to_the_first() {
        let folder = TempDir::new().unwrap();
        let folders = Folders::under(&folder.path().join("new"));
        let (tell, mut told) = unbounded_channel();
        let start = |call| first_or_told(&folders, &call, tell.clone()).unwrap();
        assert!(!start(Call::Quit));
        assert!(!folders.data().exists());
        assert!(start(Call::Show));
        assert!(!start(Call::StayInTray));
        assert!(!start(Call::Open("a link".to_owned())));
        assert!(!start(Call::Show));
        assert!(!start(Call::Quit));
        assert_eq!(told.try_recv(), Ok(Request::Open("a link".to_owned())));
        assert_eq!(told.try_recv(), Ok(Request::Show));
        assert_eq!(told.try_recv(), Ok(Request::Quit));
        assert!(told.try_recv().is_err());
    }
}
