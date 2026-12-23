//! A small Navette for the terminal, to try and test the network without an app.
//!
//! **Only for tests**: it keeps its keys in a file without any protection.
//!
//! ```text
//! navette <directory> create <relay> <setup code> <name>    creates a network on a relay just deployed
//! navette <directory> join <invitation> <name>              joins a network
//! navette <directory> run                                   stays connected, and reads commands: see `help`
//! ```
//!
//! `NAVETTE_TEST_CERTIFICATE` can name the certificate of a relay that runs on this computer.
#![allow(clippy::print_stdout, clippy::print_stderr, reason = "it is a program for the terminal")]

use navette_client::engine::{Clock, Engine, Event, Source};
use navette_client::membership::{Membership, device_keys};
use navette_client::relay::{Command, Connector, Host, Link, Place, join, set_up, synchronise, wait};
use navette_client::storage::{SecretStore, Storage};
use navette_client::{Error, Result};
use navette_core::book::{Book, Operation, Relay, Signer};
use navette_core::content::{Description, Kind};
use navette_core::device::DeviceKind;
use navette_core::icons::{CheckIcons, ICONS};
use navette_core::id::DeviceId;
use navette_core::invitation::{INVITATION_LIFETIME_MS, Invitation, Rendezvous};
use navette_core::pairing::Inviter;
use navette_core::recovery::RecoveryWords;
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;
use navette_core::words::Language;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

const USAGE: &str = "navette <directory> create <relay> <setup code> <name>
navette <directory> join <invitation> <name>
navette <directory> run";
const HELP: &str = "copy <text>            send a text to every device, like a copy
send <file>            send a file to every device
devices                list the devices
invite                 show an invitation, to add a device
remove <device>        remove a device, by the start of its identifier
quit";

struct Files(PathBuf);

impl SecretStore for Files {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let path = self.0.join(name);
        Ok(if path.exists() { Some(Zeroizing::new(fs::read(path)?)) } else { None })
    }
    fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
        fs::create_dir_all(&self.0)?;
        Ok(fs::write(self.0.join(name), secret)?)
    }
    fn delete(&self, name: &str) -> Result<()> {
        let path = self.0.join(name);
        if path.exists() { Ok(fs::remove_file(path)?) } else { Ok(()) }
    }
}

fn now() -> u64 {
    let elapsed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

struct Terminal {
    started: tokio::time::Instant,
}

impl Host for Terminal {
    fn clock(&self) -> Clock {
        Clock { wall: now(), steady: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX) }
    }
    fn event(&mut self, event: Event) {
        match event {
            Event::Clipboard { sender, description, content, .. } if description.kind == Kind::Text => {
                println!("< copy from {}: {}", short(sender), String::from_utf8_lossy(&content));
            }
            Event::File(file) => {
                println!("< file from {}: {:?}, in {}", short(file.sender), file.name, file.path.display());
            }
            event => println!("* {event:?}"),
        }
    }
    fn link(&mut self, link: Link) {
        println!("* {link:?}");
    }
    fn storage_failed(&mut self, error: Error) {
        eprintln!("! {error}");
    }
}

fn short(device: DeviceId) -> String {
    device.as_bytes().iter().take(4).fold(String::new(), |text, byte| format!("{text}{byte:02x}"))
}

fn storage(directory: &Path) -> Result<Storage> {
    Storage::open(Box::new(Files(directory.join("unprotected-secrets"))), directory.join("state"))
}

async fn create(connector: &Connector, directory: &Path, relay: &str, code: &str, name: &str) -> Result<()> {
    let relay = RelayUrl::parse(relay)?;
    let state = storage(directory)?;
    let keys = device_keys(&state)?;
    let mut rng = system_rng()?;
    let words = RecoveryWords::generate(&mut rng);
    let record = keys.record(DeviceKind::Desktop, name)?;
    let (mut book, secrets) = Book::create(&mut rng, &keys, record, Some(&words.keys()?), now())?;
    let setting = Operation::SetRelay(Some(Relay { url: relay.clone(), retention_hours: 24 }));
    book.append(Signer::Device(&keys), setting, now())?;
    set_up(connector, &relay, code, &keys, &book).await?;
    Membership::join(state, book, secrets, now())?;
    println!("recovery words: {}", *words.words(Language::English));
    Ok(())
}

async fn join_network(connector: &Connector, directory: &Path, invitation: &str, name: &str) -> Result<()> {
    let state = storage(directory)?;
    let keys = device_keys(&state)?;
    let record = keys.record(DeviceKind::Desktop, name)?;
    let joining = join(connector, Invitation::from_link(invitation)?, None, &keys, &record).await?;
    println!("icons: {}\nwaiting for the other device to accept", names(joining.icons()));
    let (joined, arrival) = joining.finish().await?;
    Membership::join(state, joined.book, joined.secrets, now())?;
    arrival.confirm().await?;
    println!("joined");
    Ok(())
}

async fn run<T: Send + 'static>(
    commands: &mpsc::UnboundedSender<Command>,
    action: impl FnOnce(&mut Engine, Clock) -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = oneshot::channel();
    let action = move |engine: &mut Engine, clock| {
        let _ = sender.send(action(engine, clock));
    };
    commands.send(Command::Run(Box::new(action))).ok()?;
    receiver.await.ok()
}

type Input = tokio::io::Lines<BufReader<tokio::io::Stdin>>;

fn names(icons: CheckIcons) -> String {
    icons.iter().filter_map(|icon| ICONS.get(usize::from(*icon)).copied()).collect::<Vec<_>>().join(" ")
}

/// Shows an invitation, and adds the device if the person accepts the icons.
async fn invite_device(
    connector: &Connector,
    directory: &Path,
    commands: &mpsc::UnboundedSender<Command>,
    input: &mut Input,
) -> Result<()> {
    let keys = device_keys(&storage(directory)?)?;
    let relay = run(commands, |engine, _| engine.relay().cloned()).await.flatten();
    let relay = relay.ok_or(navette_core::Error::NotAllowed)?;
    let rendezvous = Rendezvous::Relay(relay.clone());
    let invitation = Invitation::new(&mut system_rng()?, keys.device_id(), rendezvous);
    let text = invitation.to_link()?;
    let show = || println!("invitation: {}", *text);
    let inviter = Inviter::new(invitation, now() + INVITATION_LIFETIME_MS);
    let caller = wait(connector, Place::Relay(relay), inviter, now(), show).await?;
    let (ready, welcoming) = caller.greet(&keys, now).await?.split();
    println!("icons: {}\naccept? (yes or no)", names(ready.icons()));
    if input.next_line().await?.is_none_or(|answer| answer.trim() != "yes") {
        println!("refused");
        return Ok(());
    }
    let Some(messages) = run(commands, move |engine, clock| engine.add_device(ready, clock)).await else {
        return Ok(());
    };
    let (end, messages) = messages?;
    welcoming.finish(end, messages).await?;
    println!("added");
    Ok(())
}

/// Does what a line asks with the engine, and returns what to show.
fn act(line: &str, engine: &mut Engine, clock: Clock) -> Result<String> {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let own = engine.membership().keys().device_id();
    let state = engine.membership().book().state();
    let others: Vec<DeviceId> = state.active().map(|device| device.device_id()).filter(|id| *id != own).collect();
    match word {
        "copy" => {
            let sent = engine.send_clipboard(&Description::new(Kind::Text), rest.as_bytes(), clock)?;
            Ok(format!("> {sent:?}"))
        }
        "send" => {
            let path = Path::new(rest);
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
            let sent = engine.send_to(&Description::new(Kind::File { name }), Source::File(path), &others, clock)?;
            Ok(format!("> {sent:?}"))
        }
        "devices" => {
            let line = |device: &navette_core::book::ActiveDevice| {
                let id = device.device_id();
                format!("{} {:?}{}", short(id), device.name(), if id == own { " (this one)" } else { "" })
            };
            Ok(state.active().map(line).collect::<Vec<_>>().join("\n"))
        }
        "remove" => {
            let found = others.into_iter().find(|id| !rest.is_empty() && short(*id).starts_with(rest));
            let Some(device) = found else { return Ok("no such device".to_owned()) };
            engine.change(Operation::Remove(device), clock)?;
            Ok("removed".to_owned())
        }
        _ => Ok(HELP.to_owned()),
    }
}

async fn stay_connected(connector: &Connector, directory: &Path) -> Result<()> {
    let Ok(membership) = Membership::load(storage(directory)?)? else {
        println!("no network here yet: create or join one");
        return Ok(());
    };
    let terminal = Terminal { started: tokio::time::Instant::now() };
    let engine = Engine::new(membership, &directory.join("engine"), terminal.clock())?;
    let (commands, receiver) = mpsc::unbounded_channel();
    let running = tokio::spawn(synchronise(engine, connector.clone(), terminal, Duration::from_mins(1), receiver));
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = input.next_line().await? {
        let result = match line.trim() {
            "" => Ok(()),
            "quit" => break,
            "invite" => invite_device(connector, directory, &commands, &mut input).await,
            line => {
                let line = line.to_owned();
                match run(&commands, move |engine, clock| act(&line, engine, clock)).await {
                    Some(result) => result.map(|text| println!("{text}")),
                    None => break,
                }
            }
        };
        if let Err(error) = result {
            eprintln!("! {error}");
        }
    }
    // Dropping the commands stops the engine.
    drop(commands);
    let _ = running.await;
    Ok(())
}

async fn start(arguments: &[&str]) -> Result<bool> {
    let extra = std::env::var_os("NAVETTE_TEST_CERTIFICATE")
        .map(|path| CertificateDer::from_pem_file(path).map_err(|error| std::io::Error::other(error.to_string())))
        .transpose()?;
    let connector = Connector::new(extra)?;
    match arguments {
        [directory, "create", relay, code, name] => {
            create(&connector, Path::new(directory), relay, code, name).await?;
        }
        [directory, "join", invitation, name] => {
            join_network(&connector, Path::new(directory), invitation, name).await?;
        }
        [directory, "run"] => stay_connected(&connector, Path::new(directory)).await?,
        _ => return Ok(false),
    }
    Ok(true)
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match start(&arguments.iter().map(String::as_str).collect::<Vec<_>>()).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(error) => {
            eprintln!("! {error}");
            ExitCode::FAILURE
        }
    }
}
