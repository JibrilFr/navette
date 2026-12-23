//! The whole path, with the real relay: several devices, cuts, a removal and a recovery. `scripts/end-to-end.mjs` starts
//! the relay and runs this.
#![cfg(test)]
#![allow(clippy::print_stdout, reason = "the times help to see what is slow")]

use navette_client::engine::{Clock, Engine, Event, Sent, Source};
use navette_client::membership::{Membership, device_keys};
use navette_client::relay::{Command, Connector, Host, Link, Recovery, RelayError};
use navette_client::relay::{Place, join, set_up, synchronise, wait};
use navette_client::storage::{SecretStore, Storage};
use navette_client::{Error, Result};
use navette_core::book::{Book, Operation, Relay, Signer};
use navette_core::content::{Description, Kind};
use navette_core::device::DeviceKind;
use navette_core::id::DeviceId;
use navette_core::invitation::{INVITATION_LIFETIME_MS, Invitation, Rendezvous};
use navette_core::pairing::Inviter;
use navette_core::recovery::RecoveryWords;
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Default)]
struct Secrets(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl SecretStore for Secrets {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(self.0.lock().unwrap().get(name).cloned().map(Zeroizing::new))
    }
    fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
        self.0.lock().unwrap().insert(name.to_owned(), secret.to_vec());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

fn now() -> u64 {
    let elapsed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
    u64::try_from(elapsed.as_millis()).unwrap()
}

fn clock() -> Clock {
    // On this computer, during a test, the two clocks advance together.
    Clock { wall: now(), steady: now() }
}

#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Event(Event),
    Link(Link),
}

struct App(mpsc::UnboundedSender<Seen>);

impl Host for App {
    fn clock(&self) -> Clock {
        clock()
    }
    fn event(&mut self, event: Event) {
        let _ = self.0.send(Seen::Event(event));
    }
    fn link(&mut self, link: Link) {
        let _ = self.0.send(Seen::Link(link));
    }
    fn storage_failed(&mut self, error: Error) {
        panic!("{error}");
    }
}

/// A device whose app is running.
struct Device {
    id: DeviceId,
    directory: TempDir,
    secrets: Secrets,
    commands: mpsc::UnboundedSender<Command>,
    seen: mpsc::UnboundedReceiver<Seen>,
    running: JoinHandle<Engine>,
}

fn storage(directory: &TempDir, secrets: &Secrets) -> Storage {
    Storage::open(Box::new(secrets.clone()), directory.path().join("state")).unwrap()
}

impl Device {
    fn start(directory: TempDir, secrets: Secrets, membership: Membership, connector: &Connector) -> Self {
        let id = membership.keys().device_id();
        let engine = Engine::new(membership, &directory.path().join("engine"), clock()).unwrap();
        let (commands, receiver) = mpsc::unbounded_channel();
        let (sender, seen) = mpsc::unbounded_channel();
        let keep_alive = Duration::from_secs(5);
        let running = tokio::spawn(synchronise(engine, connector.clone(), App(sender), keep_alive, receiver));
        Self { id, directory, secrets, commands, seen, running }
    }

    async fn run<T: Send + 'static>(&self, action: impl FnOnce(&mut Engine, Clock) -> T + Send + 'static) -> T {
        let (sender, receiver) = oneshot::channel();
        let action = move |engine: &mut Engine, clock| {
            let _ = sender.send(action(engine, clock));
        };
        assert!(self.commands.send(Command::Run(Box::new(action))).is_ok(), "the app stopped");
        receiver.await.unwrap()
    }

    async fn wait_for<T>(&mut self, what: &str, mut find: impl FnMut(Seen) -> Option<T>) -> T {
        let waiting = async {
            loop {
                if let Some(found) = find(self.seen.recv().await.unwrap()) {
                    return found;
                }
            }
        };
        tokio::time::timeout(TIMEOUT, waiting).await.unwrap_or_else(|_| panic!("no {what}"))
    }

    async fn synchronised(&mut self) {
        self.wait_for("synchronisation", |seen| (seen == Seen::Event(Event::Synchronised)).then_some(())).await;
    }

    async fn copy(&self, text: &'static str) -> Sent {
        let copying = |engine: &mut Engine, clock| {
            engine.send_clipboard(&Description::new(Kind::Text), text.as_bytes(), clock).unwrap()
        };
        self.run(copying).await
    }

    /// Waits until this device knows the keys of the others.
    async fn reaches(&self, others: &[DeviceId]) {
        let others = others.to_vec();
        let start = Instant::now();
        loop {
            let others = others.clone();
            let missing = self.run(move |engine, clock| engine.membership().recipients(&others, clock.wall).1).await;
            if missing.is_empty() {
                return;
            }
            assert!(start.elapsed() < TIMEOUT, "{missing:?} cannot be reached");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn pasted(&mut self, text: &str) {
        self.wait_for(text, |seen| match seen {
            Seen::Event(Event::Clipboard { content, .. }) if *content == text.as_bytes() => Some(()),
            _ => None,
        })
        .await;
    }

    /// Stops the app, and starts it again from what it stored.
    async fn restart(self, connector: &Connector) -> Self {
        self.commands.send(Command::Stop).unwrap();
        drop(self.running.await.unwrap());
        let membership = Membership::load(storage(&self.directory, &self.secrets)).unwrap().ok().unwrap();
        Self::start(self.directory, self.secrets, membership, connector)
    }
}

/// Stands between the devices and the relay, to cut the connections.
struct Cable {
    port: u16,
    /// Every connection made before a change is cut.
    cut: watch::Sender<u64>,
    is_broken: Arc<AtomicBool>,
}

impl Cable {
    async fn new(relay: &str) -> Self {
        let listener = TcpListener::bind("localhost:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (cut, receiver) = watch::channel(0);
        let is_broken = Arc::new(AtomicBool::new(false));
        let (relay, broken) = (relay.to_owned(), Arc::clone(&is_broken));
        tokio::spawn(async move {
            loop {
                let (mut device, _) = listener.accept().await.unwrap();
                let (mut cut, relay) = (receiver.clone(), relay.clone());
                cut.mark_unchanged();
                if broken.load(Ordering::SeqCst) {
                    continue;
                }
                tokio::spawn(async move {
                    let mut relay = TcpStream::connect(relay).await.unwrap();
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut device, &mut relay) => {}
                        _ = cut.changed() => {}
                    }
                });
            }
        });
        Self { port, cut, is_broken }
    }

    fn cut(&self) {
        self.cut.send_modify(|count| *count += 1);
    }

    fn set_broken(&self, is_broken: bool) {
        self.is_broken.store(is_broken, Ordering::SeqCst);
        self.cut();
    }
}

struct Test {
    connector: Connector,
    relay: RelayUrl,
    cable: Cable,
}

impl Test {
    /// Pairs a new device with one that runs.
    async fn add(&self, inviter: &mut Device, name: &str) -> Device {
        let (directory, secrets) = (tempfile::tempdir().unwrap(), Secrets::default());
        let storage = storage(&directory, &secrets);
        let keys = device_keys(&storage).unwrap();
        let record = keys.record(DeviceKind::Phone, name).unwrap();
        let rendezvous = Rendezvous::Relay(self.relay.clone());
        let invitation = Invitation::new(&mut system_rng().unwrap(), inviter.id, rendezvous);
        let code = invitation.to_link().unwrap();
        let inviter_keys = device_keys(&self::storage(&inviter.directory, &inviter.secrets)).unwrap();
        let (is_open, opened) = oneshot::channel();
        let waiting = Inviter::new(invitation, now() + INVITATION_LIFETIME_MS);
        let inviting = async {
            let place = Place::Relay(self.relay.clone());
            let caller = wait(&self.connector, place, waiting, now(), || is_open.send(()).unwrap()).await?;
            caller.greet(&inviter_keys, now).await
        };
        let joining = async {
            opened.await.unwrap();
            join(&self.connector, Invitation::from_link(&code).unwrap(), None, &keys, &record).await
        };
        let (arrival, joining) = tokio::join!(inviting, joining);
        let (arrival, joining) = (arrival.unwrap(), joining.unwrap());
        assert_eq!(arrival.ready.icons(), joining.icons());
        let (ready, welcoming) = arrival.split();
        let (end, messages) = inviter.run(move |engine, clock| engine.add_device(ready, clock).unwrap()).await;
        let arrive = async {
            let (joined, arrival) = joining.finish().await.unwrap();
            let membership = Membership::join(storage, joined.book, joined.secrets, now()).unwrap();
            arrival.confirm().await.unwrap();
            membership
        };
        let (welcomed, membership) = tokio::join!(welcoming.finish(end, messages), arrive);
        welcomed.unwrap();
        Device::start(directory, secrets, membership, &self.connector)
    }
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is missing: run scripts/end-to-end.mjs"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a relay: run scripts/end-to-end.mjs"]
#[expect(clippy::too_many_lines, reason = "it is one story, and starting a relay for each part is slow")]
async fn devices_live_with_a_real_relay() {
    let start = Instant::now();
    let certificate = CertificateDer::from_pem_file(variable("NAVETTE_TEST_CERTIFICATE")).unwrap();
    let cable = Cable::new(&variable("NAVETTE_TEST_RELAY")).await;
    let relay = RelayUrl::parse(&format!("localhost:{}", cable.port)).unwrap();
    let test = Test { connector: Connector::new([certificate]).unwrap(), relay: relay.clone(), cable };

    // The first device creates the network and sets up the relay.
    println!("ready after {:?}", start.elapsed());
    let (directory, secrets) = (tempfile::tempdir().unwrap(), Secrets::default());
    let state = storage(&directory, &secrets);
    let keys = device_keys(&state).unwrap();
    let words = RecoveryWords::generate(&mut system_rng().unwrap()).keys().unwrap();
    let record = keys.record(DeviceKind::Laptop, "Laptop").unwrap();
    let (mut book, group) = Book::create(&mut system_rng().unwrap(), &keys, record, Some(&words), now()).unwrap();
    let setting = Operation::SetRelay(Some(Relay { url: relay.clone(), retention_hours: 24 }));
    book.append(Signer::Device(&keys), setting, now()).unwrap();
    let refused = set_up(&test.connector, &relay, "not the right setup code", &keys, &book).await;
    assert!(matches!(refused, Err(Error::Relay(RelayError::Refused))), "{refused:?}");
    set_up(&test.connector, &relay, &variable("NAVETTE_TEST_SETUP_CODE"), &keys, &book).await.unwrap();
    let membership = Membership::join(state, book, group, now()).unwrap();
    println!("set up after {:?}", start.elapsed());
    let mut laptop = Device::start(directory, secrets, membership, &test.connector);
    laptop.synchronised().await;

    // Two others join, and copies go everywhere.
    let mut phone = Box::pin(test.add(&mut laptop, "Téléphone")).await;
    phone.synchronised().await;
    let mut desktop = Box::pin(test.add(&mut phone, "Desktop")).await;
    desktop.synchronised().await;
    println!("paired after {:?}", start.elapsed());
    // Until a device has announced its keys, nobody can write to it.
    laptop.reaches(&[phone.id, desktop.id]).await;
    let sent = laptop.copy("bonjour").await;
    assert_eq!(sent.unreachable, []);
    phone.pasted("bonjour").await;
    desktop.pasted("bonjour").await;
    desktop.reaches(&[laptop.id, phone.id]).await;
    desktop.copy("salut").await;
    tokio::join!(laptop.pasted("salut"), phone.pasted("salut"));
    println!("paired and synchronised after {:?}", start.elapsed());

    // A large file, while the network is cut several times and the recipient restarts.
    let content: Vec<u8> = (0..=250_u8).cycle().take(20_000_000).collect();
    let (sending, to) = (content.clone(), phone.id);
    let sent = laptop
        .run(move |engine, clock| {
            let description = Description::new(Kind::File { name: Some("vidéo.mp4".to_owned()) });
            engine.send_to(&description, Source::Bytes(&sending), &[to], clock).unwrap()
        })
        .await;
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(400)).await;
        test.cable.cut();
    }
    phone = phone.restart(&test.connector).await;
    let find = |seen| if let Seen::Event(Event::File(file)) = seen { Some(file) } else { None };
    // It may have come just before the restart.
    let known = phone.run(|engine, _| engine.files().first().cloned()).await;
    let file = if let Some(file) = known { file } else { phone.wait_for("file", find).await };
    assert_eq!((file.item, file.name.as_deref()), (sent.items[0], Some("vidéo.mp4")));
    assert!(std::fs::read(&file.path).unwrap() == content);
    phone.run(move |engine, _| engine.file_taken(file.item).unwrap()).await;
    println!("file received after {:?}", start.elapsed());

    // Without any network, only the last copy arrives afterwards.
    test.cable.set_broken(true);
    laptop.copy("older").await;
    laptop.copy("latest").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    test.cable.set_broken(false);
    for device in [&laptop, &phone, &desktop] {
        device.commands.send(Command::CheckConnection).unwrap();
    }
    let is_copy = |seen| match seen {
        Seen::Event(Event::Clipboard { content, .. }) => Some(String::from_utf8(content.to_vec()).unwrap()),
        _ => None,
    };
    assert_eq!(desktop.wait_for("copy", is_copy).await, "latest");
    phone.pasted("latest").await;

    // The phone is stolen: the laptop removes it.
    let stolen = phone.id;
    laptop.run(move |engine, clock| engine.change(Operation::Remove(stolen), clock).unwrap()).await;
    let revoked = Seen::Link(Link::Waiting(RelayError::Revoked));
    phone.wait_for("revocation", |seen| (seen == revoked).then_some(())).await;
    laptop.copy("sans le téléphone").await;
    desktop.pasted("sans le téléphone").await;
    println!("removed after {:?}", start.elapsed());

    // Everything is lost but the words and the address.
    laptop.commands.send(Command::Stop).unwrap();
    drop(laptop.running.await.unwrap());
    let wrong = RecoveryWords::generate(&mut system_rng().unwrap()).keys().unwrap();
    let refused = Recovery::from_words(&test.connector, &relay, &wrong).await;
    assert!(matches!(refused, Err(Error::Relay(RelayError::Refused))), "{refused:?}");
    let recovery = Recovery::from_words(&test.connector, &relay, &words).await.unwrap();
    println!("book read after {:?}", start.elapsed());
    assert_eq!(recovery.unreadable(), 0);
    let mut names: Vec<_> = recovery.devices().iter().map(|device| device.name().unwrap().to_owned()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Desktop", "Laptop"]);
    let (directory, secrets) = (tempfile::tempdir().unwrap(), Secrets::default());
    let state = storage(&directory, &secrets);
    let record = device_keys(&state).unwrap().record(DeviceKind::Laptop, "Nouveau").unwrap();
    let new_words = RecoveryWords::generate(&mut system_rng().unwrap()).keys().unwrap();
    let kept = [desktop.id];
    let (book, group) = recovery.finish(&words, Some(&new_words), record, &kept, now()).await.unwrap();
    println!("reset after {:?}", start.elapsed());
    let membership = Membership::join(state, book, group, now()).unwrap();
    let mut new = Device::start(directory, secrets, membership, &test.connector);
    new.synchronised().await;
    // The relay closed every connection: a device that was kept learns the reset when it comes back.
    desktop.commands.send(Command::CheckConnection).unwrap();
    desktop.synchronised().await;
    println!("both are back after {:?}", start.elapsed());
    new.reaches(&[desktop.id]).await;
    new.copy("retrouvé").await;
    desktop.pasted("retrouvé").await;
    println!("recovered after {:?}", start.elapsed());
    for device in [new, desktop, phone] {
        device.commands.send(Command::Stop).unwrap();
        device.running.await.unwrap();
    }
}
