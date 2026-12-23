//! Adding a device, or joining a network.

use super::state::Pairing;
use super::{App, Failure, Inner, Result};
use crate::membership::{Membership, device_keys};
use crate::relay::{Place, invite, join};
use navette_core::device::DeviceKind;
use navette_core::invitation::{Invitation, Rendezvous};
use navette_core::pairing::{CheckWords, Inviter};
use navette_core::rng::system_rng;
use navette_core::words::Language;
use std::sync::Arc;
use tokio::sync::oneshot;

impl App {
    /// Shows a code to add a device: follow [`super::State::pairing`]. `language` is that of the words to compare.
    ///
    /// # Errors
    /// If this device has no network.
    pub fn invite(&self, language: Language) -> Result<()> {
        let relay = self.inner.run(|engine, _| Ok(engine.relay().cloned()))?;
        self.pair(move |inner| async move {
            let keys = device_keys(&inner.network_storage()?)?;
            let (place, rendezvous) = match relay {
                Some(relay) => (Place::Relay(relay.clone()), Rendezvous::Relay(relay)),
                None => Place::local().await.map_err(|_| Failure::NoLocalNetwork)?,
            };
            let now = inner.now();
            let invitation = Invitation::new(&mut system_rng()?, keys.device_id(), rendezvous, language, now);
            let (code, expires_at) = (invitation.to_text().to_string(), invitation.expires_at());
            let show = || inner.set_pairing(Pairing::Showing { code, expires_at });
            let invited =
                invite(&inner.connector, place, Inviter::new(invitation), &keys, || inner.now(), show).await?;
            let (ready, welcoming) = invited.split();
            inner.compare(ready.words()).await?;
            let (sender, messages) = oneshot::channel();
            inner.send(move |inner, engine, clock| {
                let _ = sender.send(engine.add_device(ready, clock));
                inner.refresh(engine);
            })?;
            let messages = messages.await.map_err(|_| Failure::NoNetwork)??;
            Ok(welcoming.finish(messages).await?)
        });
        Ok(())
    }

    /// Joins the network of the device that shows this code: follow [`super::State::pairing`].
    ///
    /// # Errors
    /// If the code is not valid, or if this device already has a network.
    pub fn join(&self, code: &str, name: &str, kind: DeviceKind) -> Result<()> {
        if self.inner.shared().running.is_some() {
            return Err(Failure::NotAllowed);
        }
        let invitation = Invitation::from_text(code.trim()).map_err(|_| Failure::InvalidCode)?;
        if invitation.expires_at() < self.inner.now() {
            return Err(Failure::ExpiredCode);
        }
        let is_local = matches!(invitation.rendezvous(), Rendezvous::Local { .. });
        let name = name.trim().to_owned();
        let keys = device_keys(&self.inner.network_storage()?)?;
        let record = keys.record(kind, &name).map_err(|_| Failure::InvalidName)?;
        self.pair(move |inner| async move {
            let joining = join(&inner.connector, invitation, &keys, &record).await.map_err(|error| {
                let failure = Failure::from(error);
                if is_local && failure == Failure::Unreachable { Failure::NoLocalNetwork } else { failure }
            })?;
            inner.compare(joining.words()).await?;
            let joined = joining.finish().await?;
            let membership = Membership::join(inner.network_storage()?, joined.book, joined.secrets, inner.now())?;
            inner.start(membership)
        });
        Ok(())
    }

    /// The person compared the words of both screens.
    pub fn answer_words(&self, are_same: bool) {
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
        drop(shared);
        self.inner.set_pairing(Pairing::None);
    }

    fn pair<F>(&self, steps: impl FnOnce(Arc<Inner>) -> F)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        self.close_pairing();
        self.inner.set_pairing(Pairing::Opening);
        let steps = steps(Arc::clone(&self.inner));
        let inner = Arc::clone(&self.inner);
        let pairing = self.runtime.spawn(async move {
            let end = match steps.await {
                Ok(()) => Pairing::Done,
                Err(failure) => Pairing::Failed(failure),
            };
            inner.set_pairing(end);
        });
        self.inner.shared().pairing = Some(pairing);
    }
}

impl Inner {
    /// Shows the words, and waits for the person.
    async fn compare(&self, words: CheckWords) -> Result<()> {
        let (sender, answer) = oneshot::channel();
        self.shared().answer = Some(sender);
        self.set_pairing(Pairing::Comparing { words: words.iter().map(|&word| word.to_owned()).collect() });
        if answer.await != Ok(true) {
            return Err(Failure::OtherDeviceLeft);
        }
        self.set_pairing(Pairing::Finishing);
        Ok(())
    }
}
