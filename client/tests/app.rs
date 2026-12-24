//! Two whole apps with the real relay, as the screens use them. `scripts/end-to-end.mjs` starts the relay and runs this.
#![cfg(test)]

use navette_client::app::{
    App, Config, Delivery, Exchange, ExchangeContent, ExchangeKind, Failure, IncomingFile, LinkState, Message,
    OutgoingFile, Pairing, Platform, Problem, ReceivedCopy, ReceivedMessage, SentFiles, State, TransferStage,
};
use navette_client::engine::Clock;
use navette_client::storage::SecretStore;
use navette_core::device::DeviceKind;
use navette_core::words::Language;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tempfile::TempDir;
use zeroize::Zeroizing;

#[derive(Default)]
struct Secrets(Mutex<BTreeMap<String, Vec<u8>>>);

impl SecretStore for Secrets {
    fn get(&self, name: &str) -> navette_client::Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(self.0.lock().unwrap().get(name).cloned().map(Zeroizing::new))
    }
    fn set(&self, name: &str, secret: &[u8]) -> navette_client::Result<()> {
        self.0.lock().unwrap().insert(name.to_owned(), secret.to_vec());
        Ok(())
    }
    fn delete(&self, name: &str) -> navette_client::Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

struct Screen {
    started: Instant,
    /// How many times the clock was read: each turn of the main loop reads it.
    turns: AtomicU64,
    copies: Mutex<Vec<ReceivedCopy>>,
    files: Mutex<Vec<IncomingFile>>,
    messages: Mutex<Vec<ReceivedMessage>>,
}

impl Platform for Screen {
    fn clock(&self) -> Clock {
        self.turns.fetch_add(1, Ordering::Relaxed);
        let wall = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis();
        let (wall, steady) = (wall.try_into().unwrap(), self.started.elapsed().as_millis().try_into().unwrap());
        Clock { wall, steady }
    }
    fn changed(&self) {}
    fn clipboard(&self, copy: ReceivedCopy) {
        self.copies.lock().unwrap().push(copy);
    }
    fn message(&self, message: ReceivedMessage) {
        self.messages.lock().unwrap().push(message);
    }
    fn file(&self, file: IncomingFile) {
        self.files.lock().unwrap().push(file);
    }
    fn not_delivered(&self, _: Option<Exchange>) {}
}

struct Phone {
    directory: TempDir,
    secrets: Arc<Secrets>,
    screen: Arc<Screen>,
    app: Option<App>,
    local_network: bool,
}

impl Phone {
    fn new() -> Self {
        Self::open(false)
    }

    fn open(local_network: bool) -> Self {
        let screen = Screen {
            started: Instant::now(),
            turns: AtomicU64::new(0),
            copies: Mutex::default(),
            files: Mutex::default(),
            messages: Mutex::default(),
        };
        let directory = tempfile::tempdir().unwrap();
        let mut phone = Self { directory, secrets: Arc::default(), screen: Arc::new(screen), app: None, local_network };
        phone.start();
        phone
    }

    fn start(&mut self) {
        self.app = None;
        let config = Config {
            directory: self.directory.path().to_owned(),
            secrets: Arc::<Secrets>::clone(&self.secrets),
            platform: Arc::<Screen>::clone(&self.screen),
            keep_alive: Duration::from_secs(5),
            local_network: self.local_network,
            extra_certificates: std::env::var("NAVETTE_TEST_CERTIFICATE")
                .iter()
                .map(|path| CertificateDer::from_pem_file(path).unwrap())
                .collect(),
        };
        self.app = Some(App::open(config).unwrap());
    }

    fn app(&self) -> &App {
        self.app.as_ref().unwrap()
    }

    fn wait<T>(&self, what: &str, find: impl Fn(&State) -> Option<T>) -> T {
        let state = || self.app().state();
        wait(&format!("{what}, but {:?}", state()), || find(&state()))
    }

    fn wait_connected(&self, devices: usize) {
        self.wait("connected", |state| {
            let network = state.network.as_ref()?;
            let connected = network.devices.iter().filter(|device| device.is_connected).count();
            (network.link == LinkState::Connected && connected == devices).then_some(())
        });
    }

    fn id_of(&self, name: &str) -> String {
        self.wait(name, |state| {
            let devices = &state.network.as_ref()?.devices;
            Some(devices.iter().find(|device| device.name == name)?.id.clone())
        })
    }

    fn wait_delivery(&self, exchange: &str, delivery: &Delivery) {
        let find = || self.app().exchange(exchange).map(|exchange| exchange.delivery);
        wait(&format!("{delivery:?}"), || (find().as_ref() == Some(delivery)).then_some(()));
    }

    fn wait_copy(&self, text: &str) -> ReceivedCopy {
        let content = ExchangeContent::Text(text.to_owned());
        wait(text, || self.screen.copies.lock().unwrap().iter().find(|copy| copy.content == content).cloned())
    }
}

fn wait<T>(what: &str, find: impl Fn() -> Option<T>) -> T {
    wait_for(Duration::from_secs(20), what, find)
}

fn wait_for<T>(time: Duration, what: &str, find: impl Fn() -> Option<T>) -> T {
    let end = Instant::now() + time;
    loop {
        if let Some(found) = find() {
            return found;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn text(text: &str) -> ExchangeContent {
    ExchangeContent::Text(text.to_owned())
}

fn pair(inviter: &Phone, new: &Phone, name: &str) {
    inviter.app().invite(false).unwrap();
    let code = inviter.wait("code", |state| match &state.pairing {
        Pairing::Showing { link } => Some(link.clone()),
        _ => None,
    });
    new.app().join(&code, "", name, DeviceKind::Phone).unwrap();
    let icons = |state: &State| match &state.pairing {
        Pairing::Comparing { icons } => Some(icons.clone()),
        _ => None,
    };
    assert_eq!(inviter.wait("icons", icons), new.wait("icons", icons));
    new.app().answer_icons(true);
    inviter.app().answer_icons(true);
    for phone in [inviter, new] {
        phone.wait("paired", |state| (state.pairing == Pairing::Done).then_some(()));
    }
}

#[test]
fn a_refusal_on_the_new_device_can_be_tried_again() {
    let (laptop, phone) = (Phone::open(true), Phone::open(true));
    laptop.app().create_local("My laptop", DeviceKind::Laptop).unwrap();
    laptop.app().invite(false).unwrap();
    let link = laptop.wait("link", |state| match &state.pairing {
        Pairing::Showing { link } => Some(link.clone()),
        _ => None,
    });
    phone.app().join(&link, "", "My phone", DeviceKind::Phone).unwrap();
    for device in [&laptop, &phone] {
        device.wait("icons", |state| matches!(state.pairing, Pairing::Comparing { .. }).then_some(()));
    }
    laptop.app().answer_icons(true);
    laptop.wait("device added", |state| (state.network.as_ref()?.devices.len() == 2).then_some(()));
    phone.app().answer_icons(false);
    // The laptop had accepted: it does not keep a device that refused.
    laptop.wait("refused", |state| (state.pairing == Pairing::Failed(Failure::OtherDeviceLeft)).then_some(()));
    laptop.wait("device removed", |state| (state.network.as_ref()?.devices.len() == 1).then_some(()));
    pair(&laptop, &phone, "My phone");
    laptop.wait("both devices", |state| (state.network.as_ref()?.devices.len() == 2).then_some(()));
}

/// Bytes that are different in each part, so that a part at the wrong place is seen.
fn bytes(length: usize) -> Vec<u8> {
    (0_u32..).flat_map(|word| word.wrapping_mul(0x9E37_79B1).to_le_bytes()).take(length).collect()
}

/// Around the limits of the parts, the largest one, and one too many.
fn files_of_every_size(laptop: &mut Phone, phone: &Phone) {
    const PART: usize = 1024 * 1024;
    let limit = usize::try_from(navette_client::engine::MAX_CONTENT_LEN).unwrap();
    let to = [laptop.id_of("My phone")];
    let prepare = |laptop: &Phone, length: usize| {
        let name = format!("{length} bytes.bin");
        let path = laptop.directory.path().join(&name);
        std::fs::write(&path, bytes(length)).unwrap();
        OutgoingFile { path, name, mime_type: None }
    };
    let receive = |length: usize| {
        let name = format!("{length} bytes.bin");
        let file = wait_for(Duration::from_secs(180), &name, || {
            phone.screen.files.lock().unwrap().iter().find(|file| file.name == name).cloned()
        });
        assert!(std::fs::read(&file.path).unwrap() == bytes(length), "{name} is different");
        phone.app().file_saved(&file.id, &name).unwrap();
    };
    let lengths = [0, 1, PART - 1, PART, PART + 1, 5 * PART];
    for length in lengths {
        laptop.app().send_files(vec![prepare(laptop, length)], &to).unwrap();
    }
    lengths.into_iter().for_each(receive);

    // The one that is too large does not keep the other from leaving.
    let sent = laptop.app().send_files(vec![prepare(laptop, limit + 1), prepare(laptop, 7)], &to).unwrap();
    assert_eq!((sent.exchanges.len(), sent.failed.len(), sent.failed[0].failure), (1, 1, Failure::TooLarge));
    receive(7);
    // The sender is closed while it sends the largest one: it goes on by itself when it starts again.
    laptop.app().send_files(vec![prepare(laptop, limit)], &to).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(phone.screen.files.lock().unwrap().iter().all(|file| file.name != format!("{limit} bytes.bin")));
    laptop.start();
    receive(limit);
}

/// The devices call each other at the local address: multicast does not work everywhere.
fn call(from: &Phone, to: &Phone) {
    let port = to.app().local_port().unwrap();
    from.app().call(SocketAddr::from(([127, 0, 0, 1], port))).unwrap();
}

fn wait_linked(phone: &Phone, devices: usize) {
    phone.wait("linked", |state| {
        let network = state.network.as_ref()?;
        assert_eq!(network.link, LinkState::Local);
        let others = network.devices.iter().filter(|device| !device.is_this && device.is_connected);
        (others.count() == devices).then_some(())
    });
}

#[test]
fn three_apps_live_without_a_relay() {
    let (mut laptop, phone, mut tablet) = (Phone::open(true), Phone::open(true), Phone::open(true));
    laptop.app().create_local("My laptop", DeviceKind::Laptop).unwrap();
    pair(&laptop, &phone, "My phone");
    call(&phone, &laptop);
    wait_linked(&laptop, 1);
    pair(&phone, &tablet, "My tablet");
    // The laptop learns it from the phone, or from the tablet itself.
    call(&tablet, &laptop);
    call(&phone, &tablet);
    for device in [&laptop, &phone, &tablet] {
        wait_linked(device, 2);
    }
    // Nothing happens: they must not use the battery.
    let turns = |device: &Phone| device.screen.turns.load(Ordering::Relaxed);
    // The names are announced a few times first.
    std::thread::sleep(Duration::from_secs(4));
    wait_for(Duration::from_secs(20), "nothing to do", || {
        let before = [&laptop, &phone, &tablet].map(turns);
        std::thread::sleep(Duration::from_secs(2));
        let after = [&laptop, &phone, &tablet].map(turns);
        after.iter().zip(before).all(|(after, before)| after - before < 20).then_some(())
    });

    laptop.app().copied(text("from the laptop"), false).unwrap();
    assert_eq!(phone.wait_copy("from the laptop").device, "My laptop");
    tablet.wait_copy("from the laptop");
    tablet.app().copied(text("from the tablet"), false).unwrap();
    laptop.wait_copy("from the tablet");

    // A phone tells the computers that someone calls. The tablet is not told.
    assert!(phone.app().tell_computers(Message::Call { is_active: true }).unwrap());
    let heard = |device: &Phone| device.screen.messages.lock().unwrap().first().cloned();
    let heard_call = wait("the call", || heard(&laptop));
    assert_eq!((heard_call.device.as_str(), heard_call.message), ("My phone", Message::Call { is_active: true }));
    laptop.app().send_message(Message::Ring { is_on: true }, &heard_call.device_id).unwrap();
    assert_eq!(wait("the ring", || heard(&phone)).message, Message::Ring { is_on: true });
    assert_eq!(heard(&tablet), None);

    // Larger than what the relay takes, and the sender is closed meanwhile.
    let length = 130 * 1024 * 1024 + 7;
    let path = laptop.directory.path().join("file");
    std::fs::write(&path, bytes(length)).unwrap();
    let to = [laptop.id_of("My phone")];
    laptop.app().send_files(vec![OutgoingFile { path, name: "large.bin".to_owned(), mime_type: None }], &to).unwrap();
    laptop.start();
    call(&phone, &laptop);
    let file =
        wait_for(Duration::from_secs(180), "the large file", || phone.screen.files.lock().unwrap().first().cloned());
    assert!(std::fs::read(&file.path).unwrap() == bytes(length));

    // A removed device does not come back.
    let removed = laptop.id_of("My tablet");
    laptop.app().remove(&removed).unwrap();
    wait_linked(&laptop, 1);
    call(&tablet, &laptop);
    laptop.app().copied(text("without the tablet"), false).unwrap();
    phone.wait_copy("without the tablet");
    // It knows why, even after a restart.
    let is_told = |state: &State| state.network.as_ref()?.problems.contains(&Problem::Removed).then_some(());
    tablet.wait("removed", is_told);
    tablet.start();
    tablet.wait("removed", is_told);
    assert_eq!(tablet.app().copied(text("nobody"), false), Ok(false));
    assert!(tablet.screen.copies.lock().unwrap().iter().all(|copy| copy.content != text("without the tablet")));
}

#[test]
fn what_is_sent_is_followed_until_it_arrives() {
    let (mut laptop, mut phone) = (Phone::open(true), Phone::open(true));
    laptop.app().create_local("Laptop", DeviceKind::Laptop).unwrap();
    pair(&laptop, &phone, "Phone");
    call(&phone, &laptop);
    wait_linked(&laptop, 1);
    let to = [laptop.id_of("Phone")];
    let path = laptop.directory.path().join("file");
    std::fs::write(&path, b"content").unwrap();
    let file = || OutgoingFile { path: path.clone(), name: "photo.jpg".to_owned(), mime_type: None };
    // A code is followed too, but not listed.
    // The phone gives its keys just after it connects.
    let code = wait("the keys", || laptop.app().send_text("123456".to_owned(), &to).ok());
    let sent = laptop.app().send_files(vec![file()], &to).unwrap();
    assert!(sent.failed.is_empty() && laptop.app().history().len() == 1);
    for exchange in [&code, &sent.exchanges[0]] {
        laptop.wait_delivery(exchange, &Delivery::Arrived);
    }

    // The phone is away: what is sent waits, even if the laptop is closed meanwhile.
    phone.app = None;
    wait_linked(&laptop, 0);
    let waiting = Delivery::Waiting { devices: vec!["Phone".to_owned()], is_stored: false };
    let copy = laptop.app().send_clipboard(text("first"), false, false).unwrap();
    let sent = laptop.app().send_files(vec![file()], &to).unwrap();
    laptop.wait_delivery(&copy, &waiting);
    laptop.app().send_clipboard(text("second"), false, false).unwrap();
    laptop.wait_delivery(&copy, &Delivery::Replaced);
    laptop.start();
    laptop.wait_delivery(&sent.exchanges[0], &waiting);
    phone.start();
    call(&phone, &laptop);
    laptop.wait_delivery(&sent.exchanges[0], &Delivery::Arrived);
    assert_eq!(laptop.app().history().iter().filter(|exchange| exchange.delivery == Delivery::Arrived).count(), 3);
    // There is nothing to send again.
    assert_eq!(laptop.app().resend(&copy), Err(Failure::NotFound));
}

#[test]
fn a_large_file_can_be_stopped_on_both_sides() {
    let (laptop, phone) = (Phone::open(true), Phone::open(true));
    laptop.app().create_local("Laptop", DeviceKind::Laptop).unwrap();
    pair(&laptop, &phone, "Phone");
    call(&phone, &laptop);
    wait_linked(&laptop, 1);
    let to = [laptop.id_of("Phone")];
    let path = laptop.directory.path().join("film.mp4");
    std::fs::File::create(&path).unwrap().set_len(300 * 1024 * 1024).unwrap();
    let transfer = |device: &Phone, stage: TransferStage| {
        device.wait("a transfer", |state| state.transfers.iter().find(|transfer| transfer.stage == stage).cloned())
    };
    let start = || {
        let file = OutgoingFile { path: path.clone(), name: "film.mp4".to_owned(), mime_type: None };
        laptop.app().send_files(vec![file], &to).unwrap()
    };
    wait("the keys", || laptop.app().send_text("hello".to_owned(), &to).ok());

    let sent = std::thread::scope(|scope| {
        let sent = scope.spawn(start);
        let preparing = transfer(&laptop, TransferStage::Preparing);
        assert_eq!(
            (preparing.name.as_str(), preparing.device.as_str(), preparing.is_sent),
            ("film.mp4", "Phone", true)
        );
        laptop.app().cancel(&preparing.id).unwrap();
        sent.join().unwrap()
    });
    assert_eq!((sent, laptop.app().history().len()), (SentFiles::default(), 1));

    let sent = start();
    let coming = transfer(&phone, TransferStage::Moving);
    assert_eq!((coming.name.as_str(), coming.device.as_str(), coming.is_sent), ("film.mp4", "Laptop", false));
    phone.app().cancel(&coming.id).unwrap();
    laptop.wait_delivery(&sent.exchanges[0], &Delivery::Refused { devices: vec!["Phone".to_owned()] });

    let sent = start();
    let going = transfer(&laptop, TransferStage::Moving);
    assert_eq!(going.id, sent.exchanges[0]);
    laptop.app().cancel(&going.id).unwrap();
    laptop.wait_delivery(&going.id, &Delivery::Cancelled);
    assert_eq!(laptop.app().cancel(&going.id), Err(Failure::NotFound));

    // Even when it was just prepared, and did not leave yet.
    let sent = std::thread::scope(|scope| {
        let sent = scope.spawn(start);
        let preparing = transfer(&laptop, TransferStage::Preparing);
        while laptop.app().state().transfers.iter().any(|transfer| transfer.stage == TransferStage::Preparing) {
            std::thread::yield_now();
        }
        laptop.app().cancel(&preparing.id).unwrap();
        sent.join().unwrap()
    });
    laptop.wait_delivery(&sent.exchanges[0], &Delivery::Cancelled);
    for device in [&laptop, &phone] {
        device.wait("nothing", |state| state.transfers.is_empty().then_some(()));
    }
    assert!(phone.screen.files.lock().unwrap().is_empty());
}

#[test]
fn a_link_can_be_opened_only_if_it_was_sent_on_purpose() {
    let (laptop, phone) = (Phone::open(true), Phone::open(true));
    laptop.app().create_local("Laptop", DeviceKind::Laptop).unwrap();
    pair(&laptop, &phone, "Phone");
    call(&phone, &laptop);
    wait_linked(&laptop, 1);
    let to = [laptop.id_of("Phone")];
    wait("the keys", || laptop.app().copied(text("https://example.org/copied"), false).ok()?.then_some(()));
    phone.wait_copy("https://example.org/copied");
    laptop.app().send_text("https://example.org/sent".to_owned(), &to).unwrap();
    laptop.app().send_clipboard(text("https://example.org/asked"), false, false).unwrap();
    phone.wait_copy("https://example.org/asked");
    laptop.app().send_message(Message::AskPhoto, &to[0]).unwrap();
    let messages = wait("the messages", || {
        let messages = phone.screen.messages.lock().unwrap();
        (messages.len() == 3).then(|| messages.iter().map(|received| received.message.clone()).collect::<Vec<_>>())
    });
    let link = |end: &str, is_shared| Message::Link { url: format!("https://example.org/{end}"), is_shared };
    assert_eq!(messages, [link("sent", true), link("asked", false), Message::AskPhoto]);
}

/// Needs a network where multicast works.
#[test]
#[ignore = "needs multicast: run it by hand"]
fn devices_find_each_other() {
    let (laptop, phone) = (Phone::open(true), Phone::open(true));
    laptop.app().create_local("My laptop", DeviceKind::Laptop).unwrap();
    pair(&laptop, &phone, "My phone");
    let start = Instant::now();
    wait_linked(&laptop, 1);
    wait_linked(&phone, 1);
    assert!(start.elapsed() < Duration::from_secs(8));
}

#[test]
#[ignore = "needs a relay: see scripts/end-to-end.mjs"]
fn two_apps_live_with_a_real_relay() {
    let relay = std::env::var("NAVETTE_TEST_RELAY").unwrap().replace("127.0.0.1", "localhost");
    // Another network of the same relay is not possible: it starts over when its code changes, so this test runs alone.
    let code = std::env::var("NAVETTE_TEST_SETUP_CODE").unwrap();
    let (mut laptop, phone) = (Phone::new(), Phone::new());
    let create = |code| laptop.app().create(&relay, code, "Laptop", DeviceKind::Laptop, Language::English);
    assert_eq!(create("a-code-that-is-wrong"), Err(Failure::Refused));
    let words = create(&code).unwrap();
    assert_eq!(words.split(' ').count(), 12);
    pair(&laptop, &phone, "Phone");
    laptop.wait_connected(2);
    phone.wait_connected(2);

    assert_eq!(laptop.app().copied(text("hello"), false), Ok(true));
    assert_eq!(phone.wait_copy("hello").device, "Laptop");
    // Android says that the clipboard changed: it must not come back.
    assert_eq!(phone.app().copied(text("hello"), false), Ok(false));
    phone.app().send_clipboard(text("123456"), false, false).unwrap();
    assert!(laptop.wait_copy("123456").one_time);
    assert_eq!(laptop.app().history().len(), 1);

    let path = laptop.directory.path().join("photo");
    std::fs::write(&path, vec![7; 3_000_000]).unwrap();
    let file = OutgoingFile { path, name: "photo.jpg".to_owned(), mime_type: Some("image/jpeg".to_owned()) };
    laptop.app().send_files(vec![file], &[laptop.id_of("Phone")]).unwrap();
    let file = wait("the file", || phone.screen.files.lock().unwrap().first().cloned());
    assert_eq!((file.name.as_str(), std::fs::metadata(&file.path).unwrap().len()), ("photo.jpg", 3_000_000));
    phone.app().file_saved(&file.id, "Download/photo.jpg").unwrap();
    assert!(!file.path.exists());
    let kind = ExchangeKind::File { name: "photo.jpg".to_owned(), location: "Download/photo.jpg".to_owned() };
    assert_eq!(phone.app().history()[0].kind, kind);

    // The clipboard is cut in one way only.
    let (from, to) = (laptop.id_of("Laptop"), laptop.id_of("Phone"));
    laptop.app().share_clipboard(&from, &to, false).unwrap();
    assert_eq!(laptop.app().copied(text("private"), false), Ok(false));
    laptop.app().share_clipboard(&from, &to, true).unwrap();
    laptop.app().rename(&to, "My phone").unwrap();
    phone.id_of("My phone");

    laptop.start();
    laptop.wait_connected(2);
    assert_eq!(laptop.app().history().len(), 2);
    phone.app().copied(text("after a restart"), false).unwrap();
    laptop.wait_copy("after a restart");
    files_of_every_size(&mut laptop, &phone);

    // Everything is lost: the words bring the network back, on a new device.
    phone.app().leave().unwrap();
    assert_eq!(phone.app().state(), State::default());
    laptop.app = None;
    let new = Phone::new();
    assert_eq!(new.app().start_recovery(&relay, &words.replacen(' ', " zoo ", 1)), Err(Failure::InvalidWords));
    let devices = new.app().start_recovery(&relay, &words).unwrap();
    assert_eq!(devices.len(), 2);
    let kept = devices.iter().find(|device| device.name == "Laptop").unwrap().id.clone();
    new.app().finish_recovery(&[kept], "New phone", DeviceKind::Phone).unwrap();
    laptop.start();
    laptop.id_of("New phone");
    laptop.wait_connected(2);
    laptop.app().copied(text("back"), false).unwrap();
    new.wait_copy("back");
}
