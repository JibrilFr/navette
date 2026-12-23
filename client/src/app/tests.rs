use super::host::safe_name;
use super::*;
use crate::storage::testing::MemorySecrets;

#[test]
fn file_names_are_safe_everywhere() {
    for (name, safe) in [
        ("photo.jpg", "photo.jpg"),
        ("../../etc/passwd", "_.._etc_passwd"),
        ("C:\\Windows\\a.exe", "C__Windows_a.exe"),
        ("con", "_con"),
        ("CON.txt", "_CON.txt"),
        ("com1.txt", "_com1.txt"),
        ("company.txt", "company.txt"),
        (" . ", "file"),
        ("", "file"),
        ("a.txt. ", "a.txt"),
        ("a\u{7}b", "a_b"),
        (".hidden", "hidden"),
    ] {
        assert_eq!(safe_name(name), safe, "{name:?}");
    }
    let long = safe_name(&format!("{}.jpg", "é".repeat(300)));
    assert!(long.len() <= 200 && long.ends_with("é.jpg"), "{long}");
}

struct Nothing;

impl Platform for Nothing {
    fn clock(&self) -> Clock {
        Clock { wall: 1_800_000_000_000, steady: 0 }
    }
    fn changed(&self) {}
    fn message(&self, _message: ReceivedMessage) {}
    fn clipboard(&self, _: ReceivedCopy) {}
    fn file(&self, _: IncomingFile) {}
    fn not_delivered(&self, _: Option<Exchange>) {}
}

#[test]
fn an_app_without_a_network_says_so() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::open(Config {
        directory: directory.path().to_owned(),
        secrets: Arc::new(MemorySecrets::default()),
        platform: Arc::new(Nothing),
        keep_alive: Duration::from_mins(1),
        local_network: false,
        extra_certificates: Vec::new(),
    })
    .unwrap();
    assert_eq!(app.state(), State::default());
    assert_eq!(app.copied(ExchangeContent::Text("a".into()), false), Err(Failure::NoNetwork));
    assert_eq!(
        app.join("navette://pair/1/nothing", "", "Phone", navette_core::device::DeviceKind::Phone),
        Err(Failure::InvalidCode)
    );
    assert_eq!(app.start_recovery("relay.example", "not words"), Err(Failure::InvalidWords));
    assert_eq!(app.remove("00"), Err(Failure::NotFound));
    app.leave().unwrap();
}

#[test]
fn the_history_is_kept_and_limited() {
    let directory = tempfile::tempdir().unwrap();
    let secrets = MemorySecrets::default();
    let storage = Storage::open(Box::new(secrets), directory.path().to_owned()).unwrap();
    let mut history = History::load(&storage, 0);
    for number in 0..105_u64 {
        let content = ExchangeContent::Text(format!("text {number}"));
        let kind = ExchangeKind::of(&content, number == 104);
        history.add(&storage, Exchange::new(number, false, "Laptop".to_owned(), kind), Some(&content), None);
    }
    let history = History::load(&storage, 200);
    let list = history.list(&[]);
    assert_eq!(list.len(), 100);
    assert_eq!(list[0].kind, ExchangeKind::Text { preview: String::new() });
    assert_eq!(list[1].kind, ExchangeKind::Text { preview: "text 103".to_owned() });
    assert_eq!(history.content(&storage, &list[0].id), Some(ExchangeContent::Text("text 104".to_owned())));
    // The index and one file for each.
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 101);
    let mut history = History::load(&storage, 7 * 24 * 3_600_000 + 50);
    assert_eq!(history.list(&[]).len(), 54);
    history.forget(&storage, None);
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn the_history_of_an_earlier_version_is_kept() {
    let directory = tempfile::tempdir().unwrap();
    let storage = Storage::open(Box::new(MemorySecrets::default()), directory.path().to_owned()).unwrap();
    let mut writer = navette_core::cbor::Writer::new();
    writer.array(1).array(7).bytes(&[1; 16]).uint(5).uint(1).text("Phone").uint(2).text("photo.jpg").text("");
    storage.write("history", &writer.into_bytes()).unwrap();
    let list = History::load(&storage, 10).list(&[]);
    assert_eq!((list.len(), list[0].device.as_str(), &list[0].delivery), (1, "Phone", &Delivery::Unknown));
}

#[test]
fn leaving_forgets_the_files_that_were_moving() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::open(Config {
        directory: directory.path().to_owned(),
        secrets: Arc::new(MemorySecrets::default()),
        platform: Arc::new(Nothing),
        keep_alive: Duration::from_mins(1),
        local_network: false,
        extra_certificates: Vec::new(),
    })
    .unwrap();
    app.create_local("Laptop", navette_core::device::DeviceKind::Laptop).unwrap();
    let (id, device, name) = ("a".to_owned(), "Phone".to_owned(), "secret.pdf".to_owned());
    let stage = TransferStage::Moving;
    let moving = Transfer { id, is_sent: false, device, name, stage, done: 1, length: 2, speed: 0 };
    app.inner.shared().moving = vec![moving];
    app.leave().unwrap();
    assert_eq!(app.state().transfers, []);
}
