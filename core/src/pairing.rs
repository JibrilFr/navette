//! Pairing a new device (`docs/protocol.md` §9), without any network: the caller carries the messages.
//!
//! | Inviter | | Joiner |
//! |---|---|---|
//! | [`Inviter::new`] | ← | [`Joiner::new`] |
//! | [`Inviter::answer`] | → | [`Joiner::read_answer`] |
//! | [`InviterHandshake::receive`] | ← | |
//! | | → | [`JoinerCheck::reveal`]: check icons |
//! | [`InviterHandshake::receive`]: check icons | ← | |
//! | the person confirms, [`InviterReady::accept`] | → | [`JoinerReady::receive`] |
//! | [`InviterEnd::confirm`] | ← | the person confirms, [`JoinerReady::finish`] |
//!
//! Each side can only go on with what the previous step returned, so no check can be skipped. Any error ends the
//! pairing: the person starts again with a new invitation.

use crate::book::{Book, Entry, GroupSecret, GroupSecrets};
use crate::cbor::{Reader, Writer};
use crate::device::{DeviceKeys, DeviceRecord};
use crate::hash::{self, label};
use crate::icons::{self, CheckIcons};
use crate::id::{DeviceId, EntryId};
use crate::invitation::Invitation;
use crate::sign::Context;
use crate::{Error, Result, rng};
use hkdf::Hkdf;
use rand_core::CryptoRng;
use sha2::Sha256;
use snow::{HandshakeState, TransportState};
use zeroize::Zeroizing;

/// The handshake must finish this soon after its first message.
pub const HANDSHAKE_TIME_MS: u64 = 30_000;

const PATTERN: &str = "Noise_XXpsk3_25519_ChaChaPoly_SHA256";
const PSK_POSITION: u8 = 3;
const MAX_MESSAGE_LEN: usize = 65_535;
/// What fits in a Noise message next to its tag and to the byte that says whether more follows.
const MAX_FRAGMENT_LEN: usize = MAX_MESSAGE_LEN - 16 - 1;
/// The new device sends little.
const MAX_JOINER_LEN: usize = 4_096;
/// The largest book that can be sent, just below what the relay forwards.
const MAX_BOOK_LEN: usize = 15 * 1024 * 1024;

/// What the new device says once it joined.
const JOINED: [u8; 1] = [1];

/// A random number that each side adds to the icons, once neither can change its own.
type Nonce = Zeroizing<[u8; 32]>;

/// The device that shows the invitation, waiting for the first message. It accepts a single attempt.
#[derive(Debug)]
pub struct Inviter {
    invitation: Invitation,
    expires_at: u64,
}

impl Inviter {
    /// Starts to wait for the device that has this invitation, until `expires_at`.
    #[must_use]
    pub fn new(invitation: Invitation, expires_at: u64) -> Self {
        Self { invitation, expires_at }
    }

    /// The invitation to show.
    #[must_use]
    pub fn invitation(&self) -> &Invitation {
        &self.invitation
    }

    /// When it stops being valid.
    #[must_use]
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    /// Reads the first message, and returns the answer to send.
    ///
    /// # Errors
    /// If the invitation has expired, or if the other device does not have it.
    pub fn answer(
        self,
        rng: &mut impl CryptoRng,
        keys: &DeviceKeys,
        message: &[u8],
        now: u64,
    ) -> Result<(InviterHandshake, Vec<u8>)> {
        if now >= self.expires_at {
            return Err(Error::InvalidInvitation);
        }
        if self.invitation.inviter().is_some_and(|inviter| inviter != keys.device_id()) {
            return Err(Error::WrongDevice);
        }
        let mut noise = handshake(&self.invitation, keys, false)?;
        read_empty(&mut noise, message)?;
        let answer = write_empty(&mut noise)?;
        let deadline = now.saturating_add(HANDSHAKE_TIME_MS);
        Ok((
            InviterHandshake {
                stage: Stage::Handshake(Box::new(noise)),
                nonce: Zeroizing::new(rng::random(rng)),
                deadline,
            },
            answer,
        ))
    }
}

/// The inviter, waiting for the end of the handshake and for the description of the new device.
pub struct InviterHandshake {
    stage: Stage,
    nonce: Nonce,
    deadline: u64,
}

enum Stage {
    Handshake(Box<HandshakeState>),
    Channel(Box<Channel>),
    /// The new device is known, and has committed to its nonce.
    Committed(Box<Committed>),
    Over,
}

struct Committed {
    channel: Box<Channel>,
    device: DeviceRecord,
    commitment: [u8; 32],
}

/// What the inviter does after a message.
pub enum InviterStep {
    /// Wait for the next message.
    Wait,
    /// Send this message, then wait.
    Send(Vec<Vec<u8>>),
    /// Show the icons.
    Ready(Box<InviterReady>),
}

impl InviterHandshake {
    /// Reads the next message, and says what comes next.
    ///
    /// # Errors
    /// If the other device does not have the invitation, is too slow, or is not what it claims to be.
    pub fn receive(&mut self, message: &[u8], now: u64) -> Result<InviterStep> {
        if now > self.deadline {
            return Err(Error::Handshake);
        }
        // Any error leaves `Over`: nothing can be tried twice.
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Handshake(mut noise) => {
                read_empty(&mut noise, message)?;
                self.stage = Stage::Channel(Box::new(Channel::new(*noise, MAX_JOINER_LEN)?));
                Ok(InviterStep::Wait)
            }
            Stage::Channel(mut channel) => {
                let Some(data) = channel.read(message)? else {
                    self.stage = Stage::Channel(channel);
                    return Ok(InviterStep::Wait);
                };
                let (device, commitment) = read_joiner(&channel, &data)?;
                // Only now: the new device can no longer choose its nonce.
                let messages = channel.write(&*self.nonce)?;
                self.stage = Stage::Committed(Box::new(Committed { channel, device, commitment }));
                Ok(InviterStep::Send(messages))
            }
            Stage::Committed(committed) => {
                let Committed { mut channel, device, commitment } = *committed;
                let nonce = channel.read_nonce(message)?;
                if commit(&channel.hash, &nonce) != commitment {
                    return Err(Error::Handshake);
                }
                let icons = check_icons(&channel.hash, &nonce, &self.nonce);
                Ok(InviterStep::Ready(Box::new(InviterReady { channel, device, icons })))
            }
            Stage::Over => Err(Error::Handshake),
        }
    }
}

/// The inviter, once it knows the new device: the person compares the icons.
pub struct InviterReady {
    channel: Box<Channel>,
    device: DeviceRecord,
    icons: CheckIcons,
}

impl InviterReady {
    /// The icons to compare with those of the other screen.
    #[must_use]
    pub fn icons(&self) -> CheckIcons {
        self.icons
    }

    /// The new device: the caller adds it to the book when the person confirms.
    #[must_use]
    pub fn device(&self) -> &DeviceRecord {
        &self.device
    }

    /// Returns what waits for the end, and the messages that give the book and the group secret to the new device. Only call this once the person
    /// has confirmed the icons, and once the device is in the book.
    ///
    /// # Errors
    /// If the new device is not in the book.
    pub fn accept(
        mut self,
        keys: &DeviceKeys,
        book: &Book,
        secrets: &GroupSecrets,
    ) -> Result<(InviterEnd, Vec<Vec<u8>>)> {
        let member = book.active_device(self.device.device_id())?;
        if !member.same_keys(&self.device) {
            return Err(Error::WrongDevice);
        }
        let (secret_id, secret) = secrets.current(book.state()).ok_or(Error::NoReceiveKey)?;
        let signed = [&self.channel.hash[..], self.device.device_id().as_bytes()].concat();
        let mut writer = Writer::new();
        writer.array(4).array(book.entries().len());
        for entry in book.entries() {
            writer.encoded(entry.encoded());
        }
        writer.bytes(&**secret.as_bytes()).bytes(secret_id.as_bytes());
        writer.bytes(&keys.identity().sign(Context::PairingInviter, &signed));
        let messages = self.channel.write(&Zeroizing::new(writer.into_bytes()))?;
        Ok((InviterEnd { channel: self.channel }, messages))
    }
}

/// The inviter, until the new device says that it joined.
pub struct InviterEnd {
    channel: Box<Channel>,
}

impl InviterEnd {
    /// Reads the last message. Without it, the person refused on the new device, or it could not join.
    ///
    /// # Errors
    /// If it is something else.
    pub fn confirm(mut self, message: &[u8]) -> Result<()> {
        let data = self.channel.read(message)?.ok_or(Error::Handshake)?;
        if *data == JOINED { Ok(()) } else { Err(Error::Handshake) }
    }
}

/// The new device, that sent its first message.
pub struct Joiner {
    invitation: Invitation,
    noise: Box<HandshakeState>,
}

impl Joiner {
    /// Starts to join, with the invitation of the other device. Returns the first message to send.
    ///
    /// # Errors
    /// If the keys are unusable.
    pub fn new(invitation: Invitation, keys: &DeviceKeys) -> Result<(Self, Vec<u8>)> {
        let mut noise = handshake(&invitation, keys, true)?;
        let message = write_empty(&mut noise)?;
        Ok((Self { invitation, noise: Box::new(noise) }, message))
    }

    /// Reads the answer of the inviter. Returns the messages to send.
    ///
    /// # Errors
    /// If the answer does not come from a device that has the invitation.
    pub fn read_answer(
        mut self,
        rng: &mut impl CryptoRng,
        keys: &DeviceKeys,
        record: &DeviceRecord,
        answer: &[u8],
    ) -> Result<(JoinerCheck, Vec<Vec<u8>>)> {
        read_empty(&mut self.noise, answer)?;
        let mut messages = vec![write_empty(&mut self.noise)?];
        let mut channel = Channel::new(*self.noise, MAX_BOOK_LEN)?;
        let mut device = Writer::new();
        record.write(&mut device);
        let device = device.into_bytes();
        let signature = keys.identity().sign(Context::PairingJoiner, &[&channel.hash[..], &device].concat());
        let mut writer = Writer::new();
        let nonce = Zeroizing::new(rng::random(rng));
        writer.array(3).encoded(&device).bytes(&signature).bytes(&commit(&channel.hash, &nonce));
        messages.extend(channel.write(&writer.into_bytes())?);
        Ok((JoinerCheck { invitation: self.invitation, channel, record: record.clone(), nonce }, messages))
    }
}

/// The new device, that committed to its nonce without showing it.
pub struct JoinerCheck {
    invitation: Invitation,
    channel: Channel,
    record: DeviceRecord,
    nonce: Nonce,
}

impl JoinerCheck {
    /// Reads the nonce of the inviter. Returns the messages to send, and the icons to show.
    ///
    /// # Errors
    /// If the message is not a nonce.
    pub fn reveal(mut self, message: &[u8]) -> Result<(JoinerReady, Vec<Vec<u8>>)> {
        let theirs = self.channel.read_nonce(message)?;
        let messages = self.channel.write(&*self.nonce)?;
        let icons = check_icons(&self.channel.hash, &self.nonce, &theirs);
        let Self { invitation, channel, record, .. } = self;
        Ok((JoinerReady { invitation, channel, record, icons, joined: None }, messages))
    }
}

/// The new device, while the person compares the icons and the inviter sends the book.
pub struct JoinerReady {
    invitation: Invitation,
    channel: Channel,
    record: DeviceRecord,
    icons: CheckIcons,
    joined: Option<Joined>,
}

/// What a new device learns: it is now part of the network.
#[derive(Debug)]
pub struct Joined {
    /// The device book, which contains this device.
    pub book: Book,
    /// The current group secret.
    pub secrets: GroupSecrets,
}

impl JoinerReady {
    /// The icons to compare with those of the other screen.
    #[must_use]
    pub fn icons(&self) -> CheckIcons {
        self.icons
    }

    /// Reads the next message. Returns whether the whole book has come, which means that the person has confirmed on
    /// the other device.
    ///
    /// # Errors
    /// If the book is not valid, or not given by the device that showed the invitation.
    pub fn receive(&mut self, message: &[u8]) -> Result<bool> {
        if self.joined.is_some() {
            return Err(Error::Handshake);
        }
        if let Some(data) = self.channel.read(message)? {
            self.joined = Some(self.read_book(&data)?);
        }
        Ok(self.joined.is_some())
    }

    /// Joins the network. Returns the messages to send once it is saved too. Only call this once the person has confirmed the icons on this device too.
    ///
    /// # Errors
    /// If the book has not come yet.
    pub fn finish(mut self) -> Result<(Joined, Vec<Vec<u8>>)> {
        let joined = self.joined.ok_or(Error::Handshake)?;
        Ok((joined, self.channel.write(&JOINED)?))
    }

    fn read_book(&self, data: &[u8]) -> Result<Joined> {
        let mut reader = Reader::new(data);
        reader.array_of(4)?;
        let count = reader.array()?;
        // The count is not trusted to reserve memory.
        let mut entries = Vec::new();
        for _ in 0..count {
            entries.push(Entry::read(&mut reader, false)?);
        }
        let secret = GroupSecret::from_bytes(Zeroizing::new(reader.fixed()?));
        let secret_id = EntryId(reader.fixed()?);
        let signature = reader.fixed()?;
        reader.finish()?;

        let book = Book::from_entries(&entries)?;
        let inviter = match self.invitation.inviter() {
            Some(inviter) => book.active_device(inviter)?,
            None => {
                book.state().active().find(|device| *device.local() == self.channel.remote).ok_or(Error::WrongDevice)?
            }
        };
        if self.channel.remote != *inviter.local() {
            return Err(Error::WrongDevice);
        }
        let signed = [&self.channel.hash[..], self.record.device_id().as_bytes()].concat();
        inviter.identity().verify(Context::PairingInviter, &signed, &signature)?;
        if !book.active_device(self.record.device_id())?.same_keys(&self.record) {
            return Err(Error::WrongDevice);
        }
        if book.state().group_secret() != Some(secret_id) {
            return Err(Error::NoReceiveKey);
        }
        let mut secrets = GroupSecrets::new();
        secrets.insert(secret_id, secret);
        Ok(Joined { book, secrets })
    }
}

/// Reads and checks the description of the new device. Returns its commitment too.
fn read_joiner(channel: &Channel, data: &[u8]) -> Result<(DeviceRecord, [u8; 32])> {
    let mut reader = Reader::new(data);
    reader.array_of(3)?;
    let before = reader.rest();
    let device = DeviceRecord::read(&mut reader, true)?;
    let length = before.len() - reader.rest().len();
    let encoded = before.get(..length).ok_or(Error::InvalidLength)?;
    let signature = reader.fixed()?;
    let commitment = reader.fixed()?;
    reader.finish()?;
    device.identity().verify(Context::PairingJoiner, &[&channel.hash[..], encoded].concat(), &signature)?;
    if channel.remote == *device.local() { Ok((device, commitment)) } else { Err(Error::WrongDevice) }
}

fn commit(handshake: &[u8; 32], nonce: &[u8; 32]) -> [u8; 32] {
    hash::hash("pairing-commit", &Zeroizing::new([&handshake[..], nonce].concat()))
}

/// The icons of §9.4. The handshake hash covers everything both devices have seen; the nonces leave one chance only to
/// someone in the middle.
fn check_icons(handshake: &[u8; 32], joiner: &[u8; 32], inviter: &[u8; 32]) -> CheckIcons {
    icons::choose(&hash::hash("check-icons", &Zeroizing::new([&handshake[..], joiner, inviter].concat())))
}

fn handshake(invitation: &Invitation, keys: &DeviceKeys, initiator: bool) -> Result<HandshakeState> {
    let prologue = invitation.prologue()?;
    let mut psk = Zeroizing::new([0; 32]);
    let salt = invitation.inviter();
    Hkdf::<Sha256>::new(salt.as_ref().map(DeviceId::as_bytes), &*invitation.psk)
        .expand(&label("pairing-psk"), &mut *psk)
        .map_err(|_| Error::InvalidLength)?;
    let builder = snow::Builder::new(PATTERN.parse()?)
        .local_private_key(&**keys.local())?
        .prologue(&prologue)?
        .psk(PSK_POSITION, &psk)?;
    Ok(if initiator { builder.build_initiator()? } else { builder.build_responder()? })
}

/// The messages of the handshake carry nothing.
fn read_empty(noise: &mut HandshakeState, message: &[u8]) -> Result<()> {
    let mut payload = [0; 256];
    if noise.read_message(message, &mut payload)? == 0 { Ok(()) } else { Err(Error::Handshake) }
}

fn write_empty(noise: &mut HandshakeState) -> Result<Vec<u8>> {
    let mut message = vec![0; 256];
    let length = noise.write_message(&[], &mut message)?;
    message.truncate(length);
    Ok(message)
}

/// The encrypted channel after the handshake. Data longer than a Noise message is cut into fragments.
struct Channel {
    noise: TransportState,
    hash: [u8; 32],
    /// The static key of the other device, proven by the handshake.
    remote: [u8; 32],
    received: Zeroizing<Vec<u8>>,
    max_len: usize,
}

impl Channel {
    fn new(noise: HandshakeState, max_len: usize) -> Result<Self> {
        let hash = noise.get_handshake_hash().try_into().map_err(|_| Error::Handshake)?;
        let remote = noise.get_remote_static().and_then(|key| key.try_into().ok()).ok_or(Error::Handshake)?;
        Ok(Self { noise: noise.into_transport_mode()?, hash, remote, received: Zeroizing::default(), max_len })
    }

    fn write(&mut self, data: &[u8]) -> Result<Vec<Vec<u8>>> {
        let count = data.len().div_ceil(MAX_FRAGMENT_LEN);
        let mut messages = Vec::with_capacity(count);
        for (index, fragment) in data.chunks(MAX_FRAGMENT_LEN).enumerate() {
            let mut payload = Zeroizing::new(Vec::with_capacity(fragment.len() + 1));
            payload.push(u8::from(index + 1 < count));
            payload.extend_from_slice(fragment);
            let mut message = vec![0; payload.len() + 16];
            let length = self.noise.write_message(&payload, &mut message)?;
            message.truncate(length);
            messages.push(message);
        }
        Ok(messages)
    }

    fn read_nonce(&mut self, message: &[u8]) -> Result<Nonce> {
        let data = self.read(message)?.ok_or(Error::Handshake)?;
        Ok(Zeroizing::new(data.as_slice().try_into().map_err(|_| Error::Handshake)?))
    }

    /// Reads a message, and returns the data once its last fragment has come.
    fn read(&mut self, message: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let mut payload = Zeroizing::new(vec![0; message.len()]);
        let length = self.noise.read_message(message, &mut payload)?;
        let (more, fragment) = payload.get(..length).and_then(<[u8]>::split_first).ok_or(Error::Handshake)?;
        if self.received.len() + fragment.len() > self.max_len {
            return Err(Error::TooLarge);
        }
        self.received.extend_from_slice(fragment);
        match more {
            0 => Ok(Some(std::mem::take(&mut self.received))),
            1 if fragment.len() == MAX_FRAGMENT_LEN => Ok(None),
            _ => Err(Error::Handshake),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::DeviceKind;
    use crate::rng::system_rng;

    #[test]
    fn a_nonce_cannot_change_once_the_other_is_known() {
        // Otherwise, someone in the middle would try nonces until both screens show the same icons.
        let mut rng = system_rng().unwrap();
        let (laptop, phone) = (DeviceKeys::generate(&mut rng), DeviceKeys::generate(&mut rng));
        let record = phone.record(DeviceKind::Phone, "Phone").unwrap();
        for is_honest in [true, false] {
            let (invitation, _) = Invitation::with_code(&mut rng);
            let (joiner, first) = Joiner::new(invitation.clone(), &phone).unwrap();
            let (mut inviter, answer) = Inviter::new(invitation, 1).answer(&mut rng, &laptop, &first, 0).unwrap();
            let (mut joiner, messages) = joiner.read_answer(&mut rng, &phone, &record, &answer).unwrap();
            inviter.receive(&messages[0], 0).unwrap();
            let InviterStep::Send(nonce) = inviter.receive(&messages[1], 0).unwrap() else { panic!("no nonce") };
            if !is_honest {
                joiner.nonce[0] ^= 1;
            }
            let (_, messages) = joiner.reveal(&nonce[0]).unwrap();
            let end = inviter.receive(&messages[0], 0);
            assert_eq!(matches!(end, Ok(InviterStep::Ready(_))), is_honest);
            assert_eq!(matches!(end, Err(Error::Handshake)), !is_honest);
        }
    }

    #[test]
    fn icons_depend_on_everything() {
        let icons = |bytes: [u8; 3]| check_icons(&[bytes[0]; 32], &[bytes[1]; 32], &[bytes[2]; 32]);
        for other in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
            assert_ne!(icons([0; 3]), icons(other));
        }
    }
}
