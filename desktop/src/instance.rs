//! Only one Navette runs for a person. Starting it again gives an order to the first one.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;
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
    /// Send the clipboard.
    SendClipboard,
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
            Some((first, _)) if first == "--history" => Self::History,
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
}

/// Another Navette may listen at this name.
pub(crate) enum Start {
    First(Instance),
    /// It received the order.
    Other,
}

/// Starts, or gives the arguments to the Navette that already runs.
pub(crate) fn start(name: &str, arguments: &[String]) -> std::io::Result<Start> {
    let name = format!(r"\\.\pipe\{name}");
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let first =
        runtime.block_on(async { ServerOptions::new().access_outbound(false).first_pipe_instance(true).create(&name) });
    match first {
        Ok(server) => Ok(Start::First(Instance { runtime, name, server })),
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            runtime.block_on(send(&name, &arguments.join("\0")))?;
            Ok(Start::Other)
        }
        Err(error) => Err(error),
    }
}

async fn send(name: &str, order: &str) -> std::io::Result<()> {
    /// Windows says that every place is taken.
    const BUSY: i32 = 231;
    let mut left = 100;
    let mut pipe = loop {
        match ClientOptions::new().read(false).write(true).open(name) {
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
        let Self { runtime, name, mut server } = self;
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
        let name = format!("navette-test-{}", std::process::id());
        let Start::First(first) = start(&name, &[]).unwrap() else { unreachable!("nothing else has this name") };
        let (sender, receiver) = channel();
        std::thread::spawn(move || first.listen(move |order| sender.send(order).unwrap()));
        for at in 0..20 {
            let arguments = ["--send".to_owned(), format!(r"C:\é {at}.txt"), "b".to_owned()];
            assert!(matches!(start(&name, &arguments).unwrap(), Start::Other));
            let expected = Order::Send(vec![PathBuf::from(format!(r"C:\é {at}.txt")), PathBuf::from("b")]);
            assert_eq!(receiver.recv_timeout(Duration::from_secs(5)).unwrap(), expected);
        }
    }

    #[test]
    fn orders_are_read_from_the_command_line() {
        let parse = |text: &str| Order::parse(&text.split(' ').map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(parse(""), Order::Open);
        assert_eq!(parse("--send"), Order::Open);
        assert_eq!(parse("--history"), Order::History);
        assert_eq!(parse("--background"), Order::Background);
        assert_eq!(parse("--send-clipboard"), Order::SendClipboard);
    }
}
