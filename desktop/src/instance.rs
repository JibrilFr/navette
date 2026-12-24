//! Only one Navette runs for a person. Starting it again gives an order to the first one.

use crate::random;
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
use tokio::runtime::{Builder, Runtime};

/// Enough for thousands of files.
const MAX_ORDER: u64 = 1024 * 1024;

/// What the command line asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    /// Show the window.
    Open,
    /// Only the icon near the clock.
    Background,
    /// Show the recent exchanges.
    History,
    /// Show them in the small window near the mouse, or close it.
    Quick,
    /// Send the clipboard.
    SendClipboard,
    /// Stop. The installer asks it.
    Quit,
    /// Send these files.
    Send(Vec<PathBuf>),
}

impl Order {
    /// Reads the arguments that follow the name of the program.
    pub(crate) fn parse(arguments: &[String]) -> Self {
        match arguments.split_first() {
            Some((first, files)) if first == "--send" && !files.is_empty() => {
                Self::Send(files.iter().map(PathBuf::from).collect())
            }
            Some((first, _)) if first == "--background" => Self::Background,
            Some((first, _)) if first == "--quit" => Self::Quit,
            Some((first, _)) if first == "--history" => Self::History,
            Some((first, _)) if first == "--quick" => Self::Quick,
            Some((first, _)) if first == "--send-clipboard" => Self::SendClipboard,
            _ => Self::Open,
        }
    }
}

/// The first Navette that runs.
pub(crate) struct Instance {
    runtime: Runtime,
    name: String,
    server: NamedPipeServer,
    /// Held as long as it runs.
    _lock: File,
}

/// Another Navette may already run.
pub(crate) enum Start {
    First(Instance),
    /// It received the order.
    Other,
}

/// Starts, or gives the arguments to the Navette that already uses this directory. The name of the pipe is new each
/// time, and only in this directory: another person on this computer cannot take it first. After an update, the previous
/// version is still closing: it has some `time` for it.
pub(crate) fn start(directory: &Path, arguments: &[String], time: Duration) -> std::io::Result<Start> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let place = directory.join("instance");
    let lock = File::create(directory.join("instance.lock"))?;
    let deadline = Instant::now() + time;
    let mut locked = lock.try_lock();
    while matches!(locked, Err(TryLockError::WouldBlock)) && Instant::now() < deadline {
        sleep(Duration::from_millis(100));
        locked = lock.try_lock();
    }
    match locked {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            runtime.block_on(send(&place, &arguments.join("\0")))?;
            return Ok(Start::Other);
        }
        Err(TryLockError::Error(error)) => return Err(error),
    }
    let name = format!(r"\\.\pipe\navette-{}", random::name()?);
    let server = runtime
        .block_on(async { ServerOptions::new().access_outbound(false).first_pipe_instance(true).create(&name) })?;
    fs::write(place, &name)?;
    Ok(Start::First(Instance { runtime, name, server, _lock: lock }))
}

/// Waits until no Navette uses this directory. Returns false if one still does after `time`.
pub(crate) fn wait_for_end(directory: &Path, time: Duration) -> bool {
    let deadline = Instant::now() + time;
    loop {
        // Without the file, none ever ran.
        let lock = File::open(directory.join("instance.lock"));
        if !lock.is_ok_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock))) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        sleep(Duration::from_millis(100));
    }
}

async fn send(place: &Path, order: &str) -> std::io::Result<()> {
    /// Windows says that every place is taken.
    const BUSY: i32 = 231;
    let mut left = 300;
    let mut pipe = loop {
        // The first one may just be starting: the name is then an old one.
        let opened = fs::read_to_string(place).and_then(|name| ClientOptions::new().read(false).write(true).open(name));
        match opened {
            Ok(pipe) => break pipe,
            Err(error) if left > 0 && (error.raw_os_error() == Some(BUSY) || error.kind() == ErrorKind::NotFound) => {
                left -= 1;
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            Err(error) => return Err(error),
        }
    };
    pipe.write_all(order.as_bytes()).await?;
    pipe.flush().await
}

impl Instance {
    /// Waits for the orders, forever. Runs in its own thread.
    pub(crate) fn listen(self, receive: impl Fn(Order)) {
        let Self { runtime, name, mut server, _lock } = self;
        runtime.block_on(async {
            loop {
                if server.connect().await.is_err() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                // The next one can come while this one is read.
                let Ok(next) = ServerOptions::new().access_outbound(false).create(&name) else { return };
                let mut current = std::mem::replace(&mut server, next).take(MAX_ORDER);
                let mut order = Vec::new();
                let read = tokio::time::timeout(Duration::from_secs(5), current.read_to_end(&mut order));
                // At its end, a pipe says that it is broken: what was read is still good.
                let _ = read.await;
                if let Ok(text) = String::from_utf8(order) {
                    let arguments: Vec<_> = text.split('\0').map(str::to_owned).collect();
                    receive(Order::parse(&arguments));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn the_second_one_gives_its_order_to_the_first() {
        let directory = tempfile::tempdir().unwrap();
        let start = |arguments: &[String]| start(directory.path(), arguments, Duration::ZERO).unwrap();
        let Start::First(first) = start(&[]) else { unreachable!("nothing else uses this directory") };
        let (sender, receiver) = channel();
        std::thread::spawn(move || first.listen(move |order| sender.send(order).unwrap()));
        for at in 0..20 {
            let arguments = ["--send".to_owned(), format!(r"C:\é {at}.txt"), "b".to_owned()];
            assert!(matches!(start(&arguments), Start::Other));
            let expected = Order::Send(vec![PathBuf::from(format!(r"C:\é {at}.txt")), PathBuf::from("b")]);
            assert_eq!(receiver.recv_timeout(Duration::from_secs(5)).unwrap(), expected);
        }
    }

    #[test]
    fn an_updated_one_waits_for_the_previous_one() {
        let directory = tempfile::tempdir().unwrap();
        let Start::First(first) = start(directory.path(), &[], Duration::ZERO).unwrap() else { unreachable!() };
        std::thread::spawn(move || {
            sleep(Duration::from_millis(300));
            drop(first);
        });
        assert!(matches!(start(directory.path(), &[], Duration::from_secs(10)).unwrap(), Start::First(_)));
    }

    #[test]
    fn the_installer_waits_for_the_end() {
        let directory = tempfile::tempdir().unwrap();
        let wait = |time| wait_for_end(directory.path(), Duration::from_millis(time));
        assert!(wait(0), "none ever ran");
        let Start::First(first) = start(directory.path(), &[], Duration::ZERO).unwrap() else { unreachable!() };
        assert!(!wait(0));
        std::thread::spawn(move || {
            sleep(Duration::from_millis(300));
            drop(first);
        });
        assert!(wait(10_000));
    }

    #[test]
    fn orders_are_read_from_the_command_line() {
        let parse = |text: &str| Order::parse(&text.split(' ').map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(parse(""), Order::Open);
        assert_eq!(parse("--send"), Order::Open);
        assert_eq!(parse("--history"), Order::History);
        assert_eq!(parse("--quit"), Order::Quit);
        assert_eq!(parse("--background"), Order::Background);
        assert_eq!(parse("--send-clipboard"), Order::SendClipboard);
    }
}
