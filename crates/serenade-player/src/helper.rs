use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    thread,
    time::Duration,
};

use serenade_core::helper::{FromHelper, PROTOCOL, ToHelper, from_line, to_line};
use serenade_win::Job;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::{Instant, sleep, timeout},
};

const PROGRAM: &str = "serenade-web.exe";
const NO_CONSOLE_WINDOW: u32 = 0x0800_0000;
const TIME_TO_END: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(50);

pub struct Link {
    pub orders: UnboundedSender<ToHelper>,
    pub news: UnboundedReceiver<FromHelper>,
    /// Ends a helper that does not answer any more, without waiting for it.
    pub kill: oneshot::Sender<()>,
}

pub type StartHelper = Arc<dyn Fn() -> io::Result<Link> + Send + Sync>;

pub fn helper_beside_this_app(data: PathBuf) -> StartHelper {
    let web = data.join("web");
    thread::spawn(move || remove_signed_in_profiles(&web));
    Arc::new(move || {
        let program = std::env::current_exe()?.with_file_name(PROGRAM);
        let mut process = Command::new(program)
            .arg(&data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(NO_CONSOLE_WINDOW)
            .kill_on_drop(true)
            .spawn()?;
        let job = Job::new()?;
        if let Some(handle) = process.raw_handle() {
            job.add(handle)?;
        }
        let input = process.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let (orders, arriving) = unbounded_channel();
        let (tell, news) = unbounded_channel();
        let (kill, killed) = oneshot::channel();
        orders.send(ToHelper::Hello(PROTOCOL)).ok();
        tokio::spawn(async move {
            tokio::select! {
                told = talk(&mut process, input, arriving, tell) => {
                    if let Err(error) = told {
                        tracing::warn!(%error, "the helper process stopped listening");
                    }
                    end(process, job).await;
                }
                Ok(()) = killed => {}
            }
        });
        Ok(Link { orders, news, kill })
    })
}

/// A helper that was killed leaves the browser profile of a sign-in behind.
fn remove_signed_in_profiles(web: &Path) {
    let folders = fs::read_dir(web).into_iter().flatten().flatten();
    for folder in folders {
        let name = folder.file_name();
        let name = name.to_string_lossy();
        let unused = web.join(format!("leftover-{name}"));
        if name.starts_with("session-") && fs::rename(folder.path(), &unused).is_ok() {
            let _ = fs::remove_dir_all(unused);
        } else if name.starts_with("leftover-") {
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

async fn talk(
    process: &mut Child,
    mut input: ChildStdin,
    mut orders: UnboundedReceiver<ToHelper>,
    news: UnboundedSender<FromHelper>,
) -> io::Result<()> {
    let output = process.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let complaints = process.stderr.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let mut output = BufReader::new(output).lines();
    let mut complaints = BufReader::new(complaints).lines();
    let mut complains = true;
    let mut is_leaving = false;
    let mut gives_up = Box::pin(sleep(Duration::MAX));
    loop {
        tokio::select! {
            order = orders.recv(), if !is_leaving => {
                let order = order.unwrap_or(ToHelper::Quit);
                if order == ToHelper::Quit {
                    is_leaving = true;
                    gives_up.as_mut().reset(Instant::now() + TIME_TO_END);
                }
                input.write_all(to_line(&order).as_bytes()).await?;
            }
            () = &mut gives_up => return Ok(()),
            line = output.next_line() => {
                let Some(line) = line? else {
                    return if is_leaving {
                        Ok(())
                    } else {
                        Err(io::ErrorKind::UnexpectedEof.into())
                    };
                };
                match from_line(&line) {
                    Ok(FromHelper::Hello(PROTOCOL)) => {}
                    Ok(FromHelper::Hello(other)) => {
                        let text = format!("it speaks version {other} of the messages");
                        return Err(io::Error::other(text));
                    }
                    Ok(message) => drop(news.send(message)),
                    Err(error) => tracing::warn!(%error, "a helper message was skipped"),
                }
            }
            line = complaints.next_line(), if complains => match line {
                Ok(Some(line)) => tracing::warn!(line, "the helper process says"),
                _ => complains = false,
            },
        }
    }
}

async fn end(mut process: Child, job: Job) {
    let deadline = Instant::now() + TIME_TO_END;
    let _ = timeout(TIME_TO_END, process.wait()).await;
    while Instant::now() < deadline && job.running().is_ok_and(|running| running > 0) {
        sleep(LOOK_EVERY).await;
    }
}
