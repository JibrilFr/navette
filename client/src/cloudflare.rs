//! Puts a relay on the Cloudflare account of the person, and updates it. They create a key for that, which is only used
//! here: it is never stored, and they delete it afterwards.
//!
//! It only ever touches relays: another Worker of the account is never replaced nor read.

use crate::app::{Failure, Result};
use crate::web;
use navette_core::relay_url::RelayUrl;
use serde_json::{Value, json};
use std::thread::sleep;
use std::time::Duration;
use zeroize::Zeroizing;

/// The version of the relay that this app contains, the same as `RELAY_VERSION` in `server/src/version.ts`.
pub const RELAY_VERSION: u64 = 1;
/// Opens the page of Cloudflare that creates a key, with the right permissions already chosen.
pub const KEY_PAGE: &str = concat!(
    "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=",
    "%5B%7B%22key%22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%2C",
    "%7B%22key%22%3A%22account_settings%22%2C%22type%22%3A%22read%22%7D%5D",
    "&accountId=%2A&zoneId=all&name=Navette",
);

const API: &str = "https://api.cloudflare.com/client/v4";
/// `npm run bundle` in `server/` writes it.
const RELAY: &str = include_str!("../relay/relay.js");
const NAME: &str = "navette-relay";
/// How many relays an account can have. More than one is already rare.
const MAX_RELAYS: usize = 9;
const MAX_ANSWER_LEN: u64 = 8 * 1024 * 1024;
const BOUNDARY: &str = "navette-6b1f0c2e9d";
/// A new address can take a minute to work everywhere.
const HEALTH_TRIES: u32 = 40;
const HEALTH_PAUSE: Duration = Duration::from_secs(3);

/// What is sent to Cloudflare.
#[derive(Clone, Copy)]
struct Request<'a> {
    method: &'a str,
    path: &'a str,
    kind: &'a str,
    body: &'a [u8],
}

/// Everything outside, so that the tests can replace it.
trait World {
    /// The status and the answer of Cloudflare.
    fn call(&self, request: Request<'_>) -> Result<(u16, Value)>;
    /// What the relay says of itself.
    fn health(&self, relay: &RelayUrl) -> Result<Health>;
    fn pause(&self);
}

/// What a relay says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Health {
    /// The first relays did not give one: it is 0.
    version: u64,
    is_ready: bool,
}

struct Real {
    agent: ureq::Agent,
    authorization: Zeroizing<String>,
}

impl World for Real {
    fn call(&self, request: Request<'_>) -> Result<(u16, Value)> {
        let request = ureq::http::Request::builder()
            .method(request.method)
            .uri(format!("{API}{}", request.path))
            .header("Authorization", self.authorization.as_str())
            .header("Content-Type", request.kind)
            .body(request.body)
            // The key has characters that no key has.
            .map_err(|_| Failure::InvalidKey)?;
        let request = self.agent.configure_request(request).allow_non_standard_methods(true).build();
        let answer = web::read(self.agent.run(request).map_err(web::unreachable)?, MAX_ANSWER_LEN)?;
        Ok((answer.status, serde_json::from_slice(&answer.body).unwrap_or(Value::Null)))
    }

    fn health(&self, relay: &RelayUrl) -> Result<Health> {
        read_health(&self.agent, relay)
    }

    fn pause(&self) {
        sleep(HEALTH_PAUSE);
    }
}

fn read_health(agent: &ureq::Agent, relay: &RelayUrl) -> Result<Health> {
    let response = agent.get(format!("{}/v1/health", relay.as_str())).call().map_err(web::unreachable)?;
    let answer = web::read(response, 4096)?;
    let answer: Value = serde_json::from_slice(&answer.body).map_err(|_| Failure::NotARelay)?;
    if answer.get("service").and_then(Value::as_str) != Some("navette-relay") {
        return Err(Failure::NotARelay);
    }
    let version = answer.get("version").and_then(Value::as_u64).unwrap_or_default();
    Ok(Health { version, is_ready: answer.get("ready") == Some(&Value::Bool(true)) })
}

fn real(key: &str) -> Real {
    let authorization = Zeroizing::new(format!("Bearer {}", key.trim()));
    Real { agent: web::agent(), authorization }
}

/// Puts a new relay on the account of this key. Returns its address, once it works. It can take a few minutes.
///
/// # Errors
/// If the key cannot do that, or if Cloudflare cannot be reached.
pub fn install(key: &str, setup_code: &str) -> Result<String> {
    Account::open(&real(key))?.install(setup_code).map(|relay| relay.as_str().to_owned())
}

/// Replaces the code of this relay by the one that this app contains. What it keeps for the devices stays.
///
/// # Errors
/// If the key cannot do that, if the relay is on another account, or if Cloudflare cannot be reached.
pub fn update(key: &str, relay: &str) -> Result<()> {
    Account::open(&real(key))?.update(&RelayUrl::parse(relay)?)
}

/// Whether this app contains a more recent relay than this one.
///
/// # Errors
/// If the relay cannot be reached.
pub fn is_old(relay: &str) -> Result<bool> {
    Ok(read_health(&web::agent(), &RelayUrl::parse(relay)?)?.version < RELAY_VERSION)
}

struct Account<'a, W> {
    world: &'a W,
    path: String,
}

impl<'a, W: World> Account<'a, W> {
    fn open(world: &'a W) -> Result<Self> {
        // Any key can ask this: one that is refused was deleted, or never existed.
        let accounts = ask(world, "GET", "/accounts", &Value::Null)
            .map_err(|failure| if failure == Failure::KeyRights { Failure::InvalidKey } else { failure })?;
        let ids: Vec<_> = accounts.as_array().into_iter().flatten().filter_map(|one| text(one, "id")).collect();
        match ids.as_slice() {
            [] => Err(Failure::KeyRights),
            [id] if id.bytes().all(|letter| letter.is_ascii_alphanumeric()) => {
                Ok(Self { world, path: format!("/accounts/{id}/workers") })
            }
            [_] => Err(Failure::Unexpected),
            _ => Err(Failure::SeveralAccounts),
        }
    }

    fn ask(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
        ask(self.world, method, &format!("{}{path}", self.path), body)
    }

    fn names(&self) -> Result<Vec<String>> {
        let scripts = self.ask("GET", "/scripts", &Value::Null)?;
        let scripts = scripts.as_array().ok_or(Failure::Unexpected)?;
        Ok(scripts.iter().filter_map(|script| text(script, "id")).map(str::to_owned).collect())
    }

    /// The end of the addresses of this account. A new account has none.
    fn subdomain(&self) -> Result<String> {
        let known = self.ask("GET", "/subdomain", &Value::Null);
        let known = known.ok().as_ref().and_then(|known| text(known, "subdomain")).map(str::to_owned);
        if let Some(known) = known.filter(|known| !known.is_empty()) {
            return Ok(known);
        }
        let random = navette_core::rng::random::<5>(&mut navette_core::rng::system_rng()?);
        let new = json!({ "subdomain": format!("navette-{}", crate::app::hex(&random)) });
        let made = self.ask("PUT", "/subdomain", &new)?;
        text(&made, "subdomain").map(str::to_owned).ok_or(Failure::Unexpected)
    }

    fn install(&self, setup_code: &str) -> Result<RelayUrl> {
        let taken = self.names()?;
        let mut names = (1..=MAX_RELAYS).map(|at| if at == 1 { NAME.to_owned() } else { format!("{NAME}-{at}") });
        // One that is there may serve other devices.
        let name = names.find(|name| !taken.contains(name)).ok_or(Failure::TooManyItems)?;
        let relay = RelayUrl::parse(&format!("https://{name}.{}.workers.dev", self.subdomain()?))?;
        self.upload(&name, Some(setup_code))?;
        let address = json!({ "enabled": true, "previews_enabled": false });
        let result = self
            .ask("POST", &format!("/scripts/{name}/subdomain"), &address)
            .and_then(|_| self.wait(&relay, |health| health.is_ready));
        if let Err(failure) = result {
            // It was just made here, and nothing uses it. The person can try again.
            let _ = self.ask("DELETE", &format!("/scripts/{name}?force=true"), &Value::Null);
            return Err(failure);
        }
        Ok(relay)
    }

    fn update(&self, relay: &RelayUrl) -> Result<()> {
        let host = relay.as_str().strip_prefix("https://").ok_or(Failure::OtherAccount)?;
        let end = format!(".{}.workers.dev", self.subdomain()?);
        let name = host.strip_suffix(&end).ok_or(Failure::OtherAccount)?;
        if !self.names()?.iter().any(|known| known == name) {
            return Err(Failure::OtherAccount);
        }
        // Only a relay is replaced.
        self.world.health(relay)?;
        self.upload(name, None)?;
        self.wait(relay, |health| health.version >= RELAY_VERSION)
    }

    fn wait(&self, relay: &RelayUrl, is_done: impl Fn(Health) -> bool) -> Result<()> {
        for _ in 0..HEALTH_TRIES {
            if self.world.health(relay).is_ok_and(&is_done) {
                return Ok(());
            }
            self.world.pause();
        }
        Err(Failure::Unreachable)
    }

    /// With a setup code, it is a new relay. Without one, it keeps the one that it has.
    fn upload(&self, name: &str, setup_code: Option<&str>) -> Result<()> {
        // Each relay of an account counts its own connections.
        let namespace = 71830 + name.rsplit('-').next().and_then(|end| end.parse::<u32>().ok()).unwrap_or(0);
        let mut bindings = vec![
            json!({ "type": "durable_object_namespace", "name": "RELAY", "class_name": "Relay" }),
            json!({ "type": "ratelimit", "name": "CONNECTIONS", "namespace_id": namespace.to_string(),
                "simple": { "limit": 60, "period": 60 } }),
        ];
        let mut metadata = json!({
            "main_module": "index.js",
            "compatibility_date": "2026-12-01",
            "observability": { "enabled": false },
        });
        let fields = metadata.as_object_mut().ok_or(Failure::Unexpected)?;
        if let Some(code) = setup_code {
            bindings.push(json!({ "type": "secret_text", "name": "SETUP_CODE", "text": code }));
            let steps = json!([{ "new_sqlite_classes": ["Relay"] }]);
            fields.insert("migrations".to_owned(), json!({ "new_tag": "v1", "steps": steps }));
        } else {
            fields.insert("keep_bindings".to_owned(), json!(["secret_text"]));
        }
        fields.insert("bindings".to_owned(), Value::Array(bindings));
        let (kind, body) = (format!("multipart/form-data; boundary={BOUNDARY}"), form(&metadata));
        let path = format!("{}/scripts/{name}", self.path);
        let request = Request { method: "PUT", path: &path, kind: &kind, body: body.as_bytes() };
        result(self.world.call(request)?).map(drop)
    }
}

fn form(metadata: &Value) -> Zeroizing<String> {
    let start = "Content-Disposition: form-data; name=";
    Zeroizing::new(format!(
        "--{BOUNDARY}\r\n{start}\"metadata\"\r\nContent-Type: application/json\r\n\r\n{metadata}\r\n\
         --{BOUNDARY}\r\n{start}\"index.js\"; filename=\"index.js\"\r\n\
         Content-Type: application/javascript+module\r\n\r\n{RELAY}\r\n--{BOUNDARY}--\r\n"
    ))
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn ask(world: &impl World, method: &str, path: &str, body: &Value) -> Result<Value> {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let request = Request { method, path, kind: "application/json", body: body.as_bytes() };
    result(world.call(request)?)
}

/// What Cloudflare gives, or what the person can do about it.
fn result((status, mut answer): (u16, Value)) -> Result<Value> {
    if answer.get("success") == Some(&Value::Bool(true)) {
        return Ok(answer.get_mut("result").map_or(Value::Null, Value::take));
    }
    let errors = answer.get("errors").and_then(Value::as_array);
    let code = errors.and_then(|errors| errors.first()).and_then(|error| error.get("code")).and_then(Value::as_i64);
    Err(match (status, code) {
        // Not written like a key, or unknown.
        (_, Some(1000 | 6003 | 6111)) | (400 | 401, Some(9109 | 10001)) => Failure::InvalidKey,
        (401 | 403, _) => Failure::KeyRights,
        (429 | 500..=599, _) => Failure::Busy,
        _ => Failure::Unexpected,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    /// An account of Cloudflare.
    struct Fake {
        accounts: usize,
        subdomain: RefCell<Option<String>>,
        scripts: RefCell<BTreeSet<String>>,
        /// What was sent for each relay.
        sent: RefCell<Vec<String>>,
        health: RefCell<Option<Health>>,
        does_answer: bool,
    }

    impl Fake {
        fn new(scripts: &[&str]) -> Self {
            Self {
                accounts: 1,
                subdomain: RefCell::new(Some("me".to_owned())),
                scripts: RefCell::new(scripts.iter().map(|&name| name.to_owned()).collect()),
                sent: RefCell::default(),
                health: RefCell::default(),
                does_answer: true,
            }
        }

        fn install(&self) -> Result<String> {
            Account::open(self)?.install("a-setup-code").map(|relay| relay.as_str().to_owned())
        }

        fn update(&self, relay: &str) -> Result<()> {
            Account::open(self)?.update(&RelayUrl::parse(relay).unwrap())
        }
    }

    impl World for Fake {
        fn call(&self, request: Request<'_>) -> Result<(u16, Value)> {
            let good = |result: Value| Ok((200, json!({ "success": true, "result": result })));
            let body = String::from_utf8(request.body.to_vec()).unwrap();
            let path = request.path.strip_prefix("/accounts/a0/workers").unwrap_or(request.path);
            let script = path.strip_prefix("/scripts/").map(|name| name.trim_end_matches("?force=true"));
            match (request.method, path, script) {
                ("GET", "/accounts", _) => {
                    good((0..self.accounts).map(|at| json!({ "id": format!("a{at}") })).collect::<Vec<_>>().into())
                }
                ("GET", "/scripts", _) => {
                    good(self.scripts.borrow().iter().map(|name| json!({ "id": name })).collect::<Vec<_>>().into())
                }
                ("GET", "/subdomain", _) => match &*self.subdomain.borrow() {
                    Some(name) => good(json!({ "subdomain": name })),
                    None => Ok((404, json!({ "success": false, "errors": [{ "code": 10007 }] }))),
                },
                ("PUT", "/subdomain", _) => {
                    let name = text(&serde_json::from_str(&body).unwrap(), "subdomain").unwrap().to_owned();
                    *self.subdomain.borrow_mut() = Some(name.clone());
                    good(json!({ "subdomain": name }))
                }
                ("PUT", _, Some(name)) => {
                    self.scripts.borrow_mut().insert(name.to_owned());
                    self.sent.borrow_mut().push(body);
                    *self.health.borrow_mut() = Some(Health { version: RELAY_VERSION, is_ready: true });
                    good(json!({}))
                }
                ("POST", _, Some(_)) => good(json!({})),
                ("DELETE", _, Some(name)) => {
                    assert!(self.scripts.borrow_mut().remove(name));
                    good(Value::Null)
                }
                _ => unreachable!("{} {path}", request.method),
            }
        }

        fn health(&self, _: &RelayUrl) -> Result<Health> {
            self.health.borrow().filter(|_| self.does_answer).ok_or(Failure::Unreachable)
        }

        fn pause(&self) {}
    }

    #[test]
    fn a_relay_is_installed_beside_the_others() {
        let fake = Fake::new(&["shop"]);
        assert_eq!(fake.install().unwrap(), "https://navette-relay.me.workers.dev");
        assert_eq!(fake.install().unwrap(), "https://navette-relay-2.me.workers.dev", "the first one stays");
        assert_eq!(fake.scripts.borrow().len(), 3);
        let sent = fake.sent.borrow();
        assert!(sent[0].contains("a-setup-code") && sent[0].contains("new_sqlite_classes"));
        assert!(sent[0].contains("71830") && sent[1].contains("71832"));
    }

    #[test]
    fn a_new_account_gets_an_address() {
        let fake = Fake { subdomain: RefCell::new(None), ..Fake::new(&[]) };
        let relay = fake.install().unwrap();
        assert!(relay.starts_with("https://navette-relay.navette-") && relay.ends_with(".workers.dev"), "{relay}");
    }

    #[test]
    fn a_relay_that_does_not_work_is_taken_away() {
        let fake = Fake { does_answer: false, ..Fake::new(&["shop"]) };
        assert_eq!(fake.install(), Err(Failure::Unreachable));
        assert_eq!(fake.scripts.borrow().iter().collect::<Vec<_>>(), ["shop"]);
    }

    #[test]
    fn an_update_keeps_the_setup_code() {
        let fake = Fake::new(&["navette-relay", "shop"]);
        *fake.health.borrow_mut() = Some(Health { version: 0, is_ready: true });
        fake.update("https://navette-relay.me.workers.dev").unwrap();
        let sent = fake.sent.borrow();
        assert!(sent[0].contains("keep_bindings") && !sent[0].contains("SETUP_CODE\""), "it is not replaced");
        assert!(!sent[0].contains("migrations"));
    }

    #[test]
    fn only_a_relay_of_this_account_is_updated() {
        let fake = Fake::new(&["navette-relay", "shop"]);
        for relay in ["https://navette-relay.other.workers.dev", "https://gone.me.workers.dev", "https://example.org"] {
            assert_eq!(fake.update(relay), Err(Failure::OtherAccount), "{relay}");
        }
        assert_eq!(fake.update("https://shop.me.workers.dev"), Err(Failure::Unreachable), "it is something else");
        assert!(fake.sent.borrow().is_empty());
    }

    #[test]
    fn the_account_must_be_clear() {
        for (accounts, failure) in [(0, Failure::KeyRights), (2, Failure::SeveralAccounts)] {
            assert_eq!(Fake { accounts, ..Fake::new(&[]) }.install(), Err(failure));
        }
    }

    #[test]
    fn a_refusal_says_what_to_do() {
        let refused = |status, code| result((status, json!({ "success": false, "errors": [{ "code": code }] })));
        assert_eq!(refused(400, 6003), Err(Failure::InvalidKey));
        assert_eq!(refused(401, 1000), Err(Failure::InvalidKey));
        assert_eq!(refused(403, 10000), Err(Failure::KeyRights));
        assert_eq!(refused(503, 1), Err(Failure::Busy));
        assert_eq!(result((502, Value::Null)), Err(Failure::Busy));
    }

    #[test]
    fn it_is_the_relay_of_this_version() {
        assert!(RELAY.contains(&format!("var RELAY_VERSION = {RELAY_VERSION};")));
    }

    #[test]
    #[ignore = "asks Cloudflare: run it by hand"]
    fn cloudflare_refuses_a_wrong_key() {
        let wrong = format!("cfut_{}", "a".repeat(40));
        for key in ["wrong", "é", wrong.as_str()] {
            assert_eq!(install(key, "code"), Err(Failure::InvalidKey), "{key}");
        }
    }
}
