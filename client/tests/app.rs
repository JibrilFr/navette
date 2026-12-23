//! Two whole apps with the real relay, as the screens use them. `scripts/end-to-end.mjs` starts the relay and runs this.
#![cfg(test)]

use navette_client::app::{
    App, Config, ExchangeContent, ExchangeKind, Failure, IncomingFile, LinkState, OutgoingFile, Pairing, Platform,
    ReceivedCopy, State,
};
use navette_client::engine::Clock;
use navette_client::storage::SecretStore;
use navette_core::device::DeviceKind;
use navette_core::words::Language;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use std::collections::BTreeMap;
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
    copies: Mutex<Vec<ReceivedCopy>>,
    files: Mutex<Vec<IncomingFile>>,
}

impl Platform for Screen {
    fn clock(&self) -> Clock {
        let wall = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis();
        let (wall, steady) = (wall.try_into().unwrap(), self.started.elapsed().as_millis().try_into().unwrap());
        Clock { wall, steady }
    }
    fn changed(&self) {}
    fn clipboard(&self, copy: ReceivedCopy) {
        self.copies.lock().unwrap().push(copy);
    }
    fn file(&self, file: IncomingFile) {
        self.files.lock().unwrap().push(file);
    }
    fn not_delivered(&self) {}
}

struct Phone {
    directory: TempDir,
    secrets: Arc<Secrets>,
    screen: Arc<Screen>,
    app: Option<App>,
}

impl Phone {
    fn new() -> Self {
        let screen = Screen { started: Instant::now(), copies: Mutex::default(), files: Mutex::default() };
        let directory = tempfile::tempdir().unwrap();
        let mut phone = Self { directory, secrets: Arc::default(), screen: Arc::new(screen), app: None };
        phone.start();
        phone
    }

    fn start(&mut self) {
        self.app = None;
        let certificate = CertificateDer::from_pem_file(std::env::var("NAVETTE_TEST_CERTIFICATE").unwrap()).unwrap();
        let config = Config {
            directory: self.directory.path().to_owned(),
            secrets: Arc::<Secrets>::clone(&self.secrets),
            platform: Arc::<Screen>::clone(&self.screen),
            keep_alive: Duration::from_secs(5),
            extra_certificates: vec![certificate],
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
    inviter.app().invite(Language::French).unwrap();
    let code = inviter.wait("code", |state| match &state.pairing {
        Pairing::Showing { code, .. } => Some(code.clone()),
        _ => None,
    });
    new.app().join(&code, name, DeviceKind::Phone).unwrap();
    let words = |state: &State| match &state.pairing {
        Pairing::Comparing { words } => Some(words.clone()),
        _ => None,
    };
    assert_eq!(inviter.wait("words", words), new.wait("words", words));
    new.app().answer_words(true);
    inviter.app().answer_words(true);
    for phone in [inviter, new] {
        phone.wait("paired", |state| (state.pairing == Pairing::Done).then_some(()));
    }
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
        let (path, name) = (laptop.directory.path().join("file"), format!("{length} bytes.bin"));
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

    assert_eq!(laptop.app().send_files(vec![prepare(laptop, limit + 1)], &to), Err(Failure::TooLarge));
    // The sender is closed while it sends the largest one: it goes on by itself when it starts again.
    laptop.app().send_files(vec![prepare(laptop, limit)], &to).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(phone.screen.files.lock().unwrap().iter().all(|file| file.name != format!("{limit} bytes.bin")));
    laptop.start();
    receive(limit);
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
