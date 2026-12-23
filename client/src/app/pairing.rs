//! Adding a device, or joining a network.

use super::state::Pairing;
use super::{App, Failure, Inner, Result};
use crate::membership::{Membership, device_keys, erase};
use crate::relay::{Caller, Place, join, wait};
use navette_core::book::Operation;
use navette_core::device::DeviceKind;
use navette_core::icons::CheckIcons;
use navette_core::id::DeviceId;
use navette_core::invitation::{CODE_LIFETIME_MS, INVITATION_LIFETIME_MS, Invitation, Rendezvous};
use navette_core::pairing::Inviter;
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;

/// Another QR code is shown after this time. The previous one works a little longer: it may just have been scanned.
const RENEWAL: Duration = Duration::from_secs(60);
/// The clock is read this often: a phone that was asleep must not show an old QR code.
const CHECK: Duration = Duration::from_secs(5);
/// How long the person has to compare the icons: the relay closes the meeting point a little later.
const COMPARISON: Duration = Duration::from_secs(60);
/// The screen may have been forgotten.
const SHOWING_TIME: Duration = Duration::from_mins(10);

type Callers = JoinSet<crate::Result<Caller>>;

impl App {
    /// Shows a QR code to add a device, or a short code to type if `by_code`: follow [`super::State::pairing`].
    ///
    /// # Errors
    /// If this device has no network.
    pub fn invite(&self, by_code: bool) -> Result<()> {
        let relay = self.inner.run(|engine, _| Ok(engine.relay().cloned()))?;
        self.pair(move |inner, turn| async move {
            let keys = device_keys(&inner.network_storage()?)?;
            let caller = if by_code {
                show_code(&inner, turn, relay).await?
            } else {
                show_qr(&inner, turn, relay, keys.device_id()).await?
            };
            inner.turn_pairing(turn, Pairing::Opening);
            let invited = caller.greet(&keys, || inner.now()).await?;
            let (ready, welcoming) = invited.split();
            inner.compare(turn, ready.icons()).await?;
            let device = ready.device().device_id();
            to_the_end(async move {
                let (sender, messages) = oneshot::channel();
                inner.send(move |inner, engine, clock| {
                    let _ = sender.send(engine.add_device(ready, clock));
                    inner.refresh(engine);
                })?;
                let (end, messages) = messages.await.map_err(|_| Failure::NoNetwork)??;
                let result = welcoming.finish(end, messages).await;
                if result.is_err() {
                    // It must not stay: the person refused on it, or it could not join.
                    inner.send(move |inner, engine, clock| {
                        let _ = engine.change(Operation::Remove(device), clock);
                        inner.refresh(engine);
                    })?;
                }
                Ok(result?)
            })
            .await
        });
        Ok(())
    }

    /// Joins the network of the device that shows this code, scanned or typed: follow [`super::State::pairing`]. With a
    /// typed code, `relay` is needed when the two devices are not on the same network; it can be empty.
    ///
    /// # Errors
    /// If the code or the address is not valid, or if this device already has a network.
    pub fn join(&self, code: &str, relay: &str, name: &str, kind: DeviceKind) -> Result<()> {
        if self.inner.shared().running.is_some() {
            return Err(Failure::NotAllowed);
        }
        let is_scanned = Invitation::is_link(code);
        let invitation = if is_scanned { Invitation::from_link(code) } else { Invitation::from_code(code) };
        let invitation = invitation.map_err(|_| Failure::InvalidCode)?;
        let relay = if relay.trim().is_empty() { None } else { Some(RelayUrl::parse(relay.trim())?) };
        let is_local = matches!(invitation.rendezvous(), Some(Rendezvous::Local { .. }));
        let name = name.trim().to_owned();
        let Err(storage) = Membership::load(self.inner.network_storage()?)? else {
            return Err(Failure::NotAllowed);
        };
        // New keys each time: a device that was removed after an attempt cannot come back with the same ones.
        erase(&storage)?;
        let keys = device_keys(&storage)?;
        let record = keys.record(kind, &name).map_err(|_| Failure::InvalidName)?;
        self.pair(move |inner, turn| async move {
            let joining = join(&inner.connector, invitation, relay.as_ref(), &keys, &record).await;
            let joining = joining.map_err(|error| match Failure::from(error) {
                Failure::CodeNotFound if is_scanned => Failure::ExpiredCode,
                Failure::Unreachable if is_local => Failure::NoLocalNetwork,
                failure => failure,
            })?;
            inner.compare(turn, joining.icons()).await?;
            let (joined, arrival) = joining.finish().await?;
            to_the_end(async move {
                let storage = inner.network_storage()?;
                inner.start(Membership::join(storage, joined.book, joined.secrets, inner.now())?)?;
                // This device is in the network, whatever happens to the other one.
                let _ = arrival.confirm().await;
                Ok(())
            })
            .await
        });
        Ok(())
    }

    /// The person compared the icons of both screens.
    pub fn answer_icons(&self, are_same: bool) {
        let answer = self.inner.shared().answer.take();
        if let Some(answer) = answer {
            let _ = answer.send(are_same);
        }
    }

    /// Stops adding a device or joining a network, or forgets how it ended.
    pub fn close_pairing(&self) {
        let mut shared = self.inner.shared();
        if let Some(pairing) = shared.pairing.take() {
            pairing.abort();
        }
        shared.answer = None;
        shared.pairing_turn += 1;
        drop(shared);
        self.inner.set_pairing(Pairing::None);
    }

    fn pair<F>(&self, steps: impl FnOnce(Arc<Inner>, u64) -> F)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        self.close_pairing();
        self.inner.set_pairing(Pairing::Opening);
        let turn = self.inner.shared().pairing_turn;
        let steps = steps(Arc::clone(&self.inner), turn);
        let inner = Arc::clone(&self.inner);
        let pairing = self.runtime.spawn(async move {
            let end = match steps.await {
                Ok(()) => Pairing::Done,
                Err(failure) => Pairing::Failed(failure),
            };
            inner.turn_pairing(turn, end);
        });
        self.inner.shared().pairing = Some(pairing);
    }
}

impl Inner {
    /// Shows the icons, and waits for the person.
    async fn compare(&self, turn: u64, icons: CheckIcons) -> Result<()> {
        let (sender, answer) = oneshot::channel();
        self.shared().answer = Some(sender);
        self.turn_pairing(turn, Pairing::Comparing { icons: icons.to_vec() });
        match tokio::time::timeout(COMPARISON, answer).await {
            Ok(Ok(true)) => {}
            Ok(_) => return Err(Failure::OtherDeviceLeft),
            Err(_) => return Err(Failure::ExpiredCode),
        }
        self.turn_pairing(turn, Pairing::Finishing);
        Ok(())
    }
}

/// Finishes these steps even if the person leaves the screen: both devices must agree on whether one was added.
async fn to_the_end(steps: impl Future<Output = Result<()>> + Send + 'static) -> Result<()> {
    tokio::spawn(steps).await.unwrap_or(Err(Failure::Unexpected))
}

/// Shows a QR code, then another one from time to time, until a device scans one of them.
async fn show_qr(inner: &Arc<Inner>, turn: u64, relay: Option<RelayUrl>, own: DeviceId) -> Result<Caller> {
    let mut callers = Callers::new();
    let start = inner.now();
    let mut renewed_at = None;
    let mut renewal = tokio::time::interval(CHECK);
    renewal.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = renewal.tick() => {
                let since = |time: u64| Duration::from_millis(inner.now().saturating_sub(time));
                if since(start) >= SHOWING_TIME {
                    return Err(Failure::ExpiredCode);
                }
                if renewed_at.is_some_and(|time| since(time) < RENEWAL) {
                    continue;
                }
                renewed_at = Some(inner.now());
                let place = match &relay {
                    Some(relay) => Ok((Place::Relay(relay.clone()), Rendezvous::Relay(relay.clone()))),
                    None => Place::local().await,
                };
                match place {
                    Ok((place, rendezvous)) => {
                        let invitation = Invitation::new(&mut system_rng()?, own, rendezvous);
                        let shown = Pairing::Showing { link: invitation.to_link()?.to_string() };
                        show((inner, turn), &mut callers, place, invitation, INVITATION_LIFETIME_MS, shown);
                    }
                    Err(_) if callers.is_empty() => return Err(Failure::NoLocalNetwork),
                    Err(_) => {}
                }
            }
            Some(caller) = callers.join_next() => match caller {
                Ok(Ok(caller)) if !caller.is_late(inner.now()) => return Ok(caller),
                // Another one is still shown.
                _ if !callers.is_empty() => {}
                Ok(Err(error)) => return Err(error.into()),
                Ok(Ok(_)) => return Err(Failure::ExpiredCode),
                Err(_) => return Err(Failure::Unexpected),
            },
        }
    }
}

/// Shows a code to type, and waits for the other device on the local network and at the relay.
async fn show_code(inner: &Arc<Inner>, turn: u64, relay: Option<RelayUrl>) -> Result<Caller> {
    let (invitation, code) = Invitation::with_code(&mut system_rng()?);
    let mut places: Vec<Place> = relay.map(Place::Relay).into_iter().collect();
    places.extend(Place::local().await.ok().map(|(place, _)| place));
    let mut callers = Callers::new();
    for place in places {
        let shown = Pairing::ShowingCode { code: code.to_string() };
        show((inner, turn), &mut callers, place, invitation.clone(), CODE_LIFETIME_MS, shown);
    }
    let mut failure = Failure::NoLocalNetwork;
    while let Some(caller) = callers.join_next().await {
        match caller {
            Ok(Ok(caller)) => return Ok(caller),
            Ok(Err(error)) => failure = error.into(),
            Err(_) => failure = Failure::Unexpected,
        }
    }
    Err(failure)
}

/// Waits for a device at this place, and shows the invitation once it can come.
fn show(
    (inner, turn): (&Arc<Inner>, u64),
    callers: &mut Callers,
    place: Place,
    invitation: Invitation,
    lifetime: u64,
    shown: Pairing,
) {
    let inner = Arc::clone(inner);
    callers.spawn(async move {
        let now = inner.now();
        let inviter = Inviter::new(invitation, now.saturating_add(lifetime));
        wait(&inner.connector, place, inviter, now, || inner.turn_pairing(turn, shown)).await
    });
}
