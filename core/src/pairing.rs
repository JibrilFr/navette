//! Pairing a new device (`docs/protocol.md` §9), without any network: the caller carries the messages.
//!
//! | Inviter | | Joiner |
//! |---|---|---|
//! | [`Inviter::new`] | ← | [`Joiner::new`] |
//! | [`Inviter::answer`] | → | [`Joiner::read_answer`]: check words |
//! | [`InviterHandshake::receive`]: check words | ← | |
//! | the person confirms, [`InviterReady::accept`] | → | [`JoinerReady::receive`] |
//! | | | the person confirms, [`JoinerReady::finish`] |
//!
//! Each side can only go on with what the previous step returned, so no check can be skipped. Any error ends the
//! pairing: the person starts again with a new QR code.

use crate::book::{Book, Entry, GroupSecret, GroupSecrets};
use crate::cbor::{Reader, Writer};
use crate::device::{DeviceKeys, DeviceRecord};
use crate::hash::label;
use crate::id::EntryId;
use crate::invitation::Invitation;
use crate::sign::Context;
use crate::{Error, Result};
use hkdf::Hkdf;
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

/// The four words that both screens must show.
pub type CheckWords = [&'static str; 4];

/// The device that shows the QR code, waiting for the first message. It accepts a single attempt.
#[derive(Debug)]
pub struct Inviter {
    invitation: Invitation,
}

impl Inviter {
    /// Starts to wait for the device that scanned this invitation.
    #[must_use]
    pub fn new(invitation: Invitation) -> Self {
        Self { invitation }
    }

    /// The invitation to show.
    #[must_use]
    pub fn invitation(&self) -> &Invitation {
        &self.invitation
    }

    /// Reads the first message, and returns the answer to send.
    ///
    /// # Errors
    /// If the invitation has expired, or if the other device did not scan it.
    pub fn answer(self, keys: &DeviceKeys, message: &[u8], now: u64) -> Result<(InviterHandshake, Vec<u8>)> {
        if now >= self.invitation.expires_at() {
            return Err(Error::InvalidInvitation);
        }
        if self.invitation.inviter() != keys.device_id() {
            return Err(Error::WrongDevice);
        }
        let mut noise = handshake(&self.invitation, keys, false)?;
        read_empty(&mut noise, message)?;
        let answer = write_empty(&mut noise)?;
        let deadline = now.saturating_add(HANDSHAKE_TIME_MS);
        Ok((
            InviterHandshake { invitation: self.invitation, stage: Stage::Handshake(Box::new(noise)), deadline },
            answer,
        ))
    }
}

/// The inviter, waiting for the end of the handshake and for the description of the new device.
pub struct InviterHandshake {
    invitation: Invitation,
    stage: Stage,
    deadline: u64,
}

enum Stage {
    Handshake(Box<HandshakeState>),
    Channel(Box<Channel>),
    Over,
}

impl InviterHandshake {
    /// Reads the next message. Once the new device is known, returns what to show to the person.
    ///
    /// # Errors
    /// If the other device did not scan the invitation, is too slow, or is not what it claims to be.
    pub fn receive(&mut self, message: &[u8], now: u64) -> Result<Option<InviterReady>> {
        if now > self.deadline {
            return Err(Error::Handshake);
        }
        // Any error leaves `Over`: nothing can be tried twice.
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Handshake(mut noise) => {
                read_empty(&mut noise, message)?;
                self.stage = Stage::Channel(Box::new(Channel::new(*noise, MAX_JOINER_LEN)?));
                Ok(None)
            }
            Stage::Channel(mut channel) => {
                let Some(data) = channel.read(message)? else {
                    self.stage = Stage::Channel(channel);
                    return Ok(None);
                };
                let device = read_joiner(&channel, &data)?;
                let words = check_words(&self.invitation, &channel.hash)?;
                Ok(Some(InviterReady { channel, device, words }))
            }
            Stage::Over => Err(Error::Handshake),
        }
    }
}

/// The inviter, once it knows the new device: the person compares the words.
pub struct InviterReady {
    channel: Box<Channel>,
    device: DeviceRecord,
    words: CheckWords,
}

impl InviterReady {
    /// The words to compare with those of the other screen.
    #[must_use]
    pub fn words(&self) -> CheckWords {
        self.words
    }

    /// The new device: the caller adds it to the book when the person confirms.
    #[must_use]
    pub fn device(&self) -> &DeviceRecord {
        &self.device
    }

    /// Returns the messages that give the book and the group secret to the new device. Only call this once the person
    /// has confirmed the words, and once the device is in the book.
    ///
    /// # Errors
    /// If the new device is not in the book.
    pub fn accept(mut self, keys: &DeviceKeys, book: &Book, secrets: &GroupSecrets) -> Result<Vec<Vec<u8>>> {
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
        self.channel.write(&Zeroizing::new(writer.into_bytes()))
    }
}

/// The new device, that sent its first message.
pub struct Joiner {
    invitation: Invitation,
    noise: Box<HandshakeState>,
}

impl Joiner {
    /// Starts to join, after scanning an invitation. Returns the first message to send.
    ///
    /// # Errors
    /// If the keys are unusable.
    pub fn new(invitation: Invitation, keys: &DeviceKeys) -> Result<(Self, Vec<u8>)> {
        let mut noise = handshake(&invitation, keys, true)?;
        let message = write_empty(&mut noise)?;
        Ok((Self { invitation, noise: Box::new(noise) }, message))
    }

    /// Reads the answer of the inviter. Returns the messages to send, and the words to show.
    ///
    /// # Errors
    /// If the answer does not come from the device that showed the QR code.
    pub fn read_answer(
        mut self,
        keys: &DeviceKeys,
        record: &DeviceRecord,
        answer: &[u8],
    ) -> Result<(JoinerReady, Vec<Vec<u8>>)> {
        read_empty(&mut self.noise, answer)?;
        let mut messages = vec![write_empty(&mut self.noise)?];
        let mut channel = Channel::new(*self.noise, MAX_BOOK_LEN)?;
        let mut device = Writer::new();
        record.write(&mut device);
        let device = device.into_bytes();
        let signature = keys.identity().sign(Context::PairingJoiner, &[&channel.hash[..], &device].concat());
        let mut writer = Writer::new();
        writer.array(2).encoded(&device).bytes(&signature);
        messages.extend(channel.write(&writer.into_bytes())?);
        let words = check_words(&self.invitation, &channel.hash)?;
        let ready = JoinerReady { invitation: self.invitation, channel, record: record.clone(), words, joined: None };
        Ok((ready, messages))
    }
}

/// The new device, while the person compares the words and the inviter sends the book.
pub struct JoinerReady {
    invitation: Invitation,
    channel: Channel,
    record: DeviceRecord,
    words: CheckWords,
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
    /// The words to compare with those of the other screen.
    #[must_use]
    pub fn words(&self) -> CheckWords {
        self.words
    }

    /// Reads the next message. Returns whether the whole book has come, which means that the person has confirmed on
    /// the other device.
    ///
    /// # Errors
    /// If the book is not valid, or not given by the device that showed the QR code.
    pub fn receive(&mut self, message: &[u8]) -> Result<bool> {
        if self.joined.is_some() {
            return Err(Error::Handshake);
        }
        if let Some(data) = self.channel.read(message)? {
            self.joined = Some(self.read_book(&data)?);
        }
        Ok(self.joined.is_some())
    }

    /// Joins the network. Only call this once the person has confirmed the words on this device too.
    ///
    /// # Errors
    /// If the book has not come yet.
    pub fn finish(self) -> Result<Joined> {
        self.joined.ok_or(Error::Handshake)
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
        let inviter = book.active_device(self.invitation.inviter())?;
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

/// Reads and checks the description of the new device.
fn read_joiner(channel: &Channel, data: &[u8]) -> Result<DeviceRecord> {
    let mut reader = Reader::new(data);
    reader.array_of(2)?;
    let before = reader.rest();
    let device = DeviceRecord::read(&mut reader, true)?;
    let length = before.len() - reader.rest().len();
    let encoded = before.get(..length).ok_or(Error::InvalidLength)?;
    let signature = reader.fixed()?;
    reader.finish()?;
    device.identity().verify(Context::PairingJoiner, &[&channel.hash[..], encoded].concat(), &signature)?;
    if channel.remote == *device.local() { Ok(device) } else { Err(Error::WrongDevice) }
}

fn derive(invitation: &Invitation, secret: &[u8], name: &str, output: &mut [u8]) -> Result<()> {
    Hkdf::<Sha256>::new(Some(invitation.inviter().as_bytes()), secret)
        .expand(&label(name), output)
        .map_err(|_| Error::InvalidLength)
}

/// The words of §9.4: 44 bits of the handshake hash, which covers everything both devices have seen.
fn check_words(invitation: &Invitation, hash: &[u8; 32]) -> Result<CheckWords> {
    let mut bytes = [0; 8];
    derive(invitation, hash, "check-words", &mut bytes)?;
    let bits = u64::from_be_bytes(bytes);
    let mut words = [""; 4];
    for (position, word) in words.iter_mut().enumerate() {
        let index = u16::try_from(bits >> (53 - 11 * position) & 0x7ff).map_err(|_| Error::InvalidLength)?;
        *word = invitation.language().word(index).ok_or(Error::InvalidLength)?;
    }
    Ok(words)
}

fn handshake(invitation: &Invitation, keys: &DeviceKeys, initiator: bool) -> Result<HandshakeState> {
    let mut prologue = Zeroizing::new(label("pairing"));
    prologue.extend_from_slice(&invitation.encode());
    let mut psk = Zeroizing::new([0; 32]);
    derive(invitation, &*invitation.psk, "pairing-psk", &mut *psk)?;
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
