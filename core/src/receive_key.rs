//! Receive keys (`docs/protocol.md` §3.2): one per day, announced to the other devices, then destroyed.

use crate::cbor::{Reader, Writer};
use crate::id::{DeviceId, NetworkId};
use crate::sign::{Context, IdentityKey, IdentityPublicKey, Signature};
use crate::{Error, Result, SUITE_1, envelope, is_defined_suite, rng};
use rand_core::CryptoRng;
use std::fmt;
use zeroize::Zeroizing;

/// Length of an epoch, in milliseconds: one UTC day.
pub const EPOCH_MS: u64 = 86_400_000;

/// A key is never announced for more than this long after its epoch.
const MAX_LIFETIME_AFTER_EPOCH_MS: u64 = 8 * EPOCH_MS;

/// Returns the epoch of a Unix time in milliseconds.
#[must_use]
pub fn epoch_at(now: u64) -> u64 {
    now / EPOCH_MS
}

/// Returns when a key of `epoch` expires: the end of the epoch, plus the relay's retention, plus one day.
#[must_use]
pub fn expiry(epoch: u64, retention_hours: u64) -> u64 {
    let retention = retention_hours.saturating_mul(3_600_000);
    epoch.saturating_add(2).saturating_mul(EPOCH_MS).saturating_add(retention)
}

/// The secret part of a receive key. It is erased from memory when dropped; the platform must also erase its copy once
/// [`Self::not_after`] has passed.
pub struct ReceiveKey {
    epoch: u64,
    not_after: u64,
    secret: Zeroizing<[u8; 32]>,
}

impl ReceiveKey {
    /// Creates the key of an epoch.
    pub fn generate(rng: &mut impl CryptoRng, epoch: u64, not_after: u64) -> Self {
        Self { epoch, not_after, secret: Zeroizing::new(rng::random(rng)) }
    }

    /// Restores a key from the platform's protected storage.
    #[must_use]
    pub fn from_secret(epoch: u64, not_after: u64, secret: Zeroizing<[u8; 32]>) -> Self {
        Self { epoch, not_after, secret }
    }

    /// Returns the secret, to be kept in the platform's protected storage and nowhere else.
    #[must_use]
    pub fn secret(&self) -> &Zeroizing<[u8; 32]> {
        &self.secret
    }

    /// The epoch the key was made for.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// When the key must be destroyed (Unix time in milliseconds).
    #[must_use]
    pub fn not_after(&self) -> u64 {
        self.not_after
    }

    /// Makes the announcement that tells the other devices about this key.
    ///
    /// # Errors
    /// If the key is unusable.
    pub fn announce(&self, identity: &IdentityKey, network_id: NetworkId) -> Result<Announcement> {
        let mut announcement = Announcement {
            network_id,
            device_id: identity.device_id(),
            suite: SUITE_1,
            epoch: self.epoch,
            public_key: envelope::public_key(&self.secret)?,
            not_after: self.not_after,
            signature: [0; 64],
        };
        announcement.signature = identity.sign(Context::ReceiveKey, &announcement.signed_part());
        Ok(announcement)
    }
}

impl fmt::Debug for ReceiveKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ReceiveKey(epoch {}, <redacted>)", self.epoch)
    }
}

/// A signed announcement: "until `not_after`, encrypt to me with this key".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    network_id: NetworkId,
    device_id: DeviceId,
    suite: u64,
    epoch: u64,
    public_key: [u8; 32],
    not_after: u64,
    signature: Signature,
}

/// What an announcement is checked against.
#[derive(Clone, Copy, Debug)]
pub struct AnnouncementPolicy {
    /// The network of the device that checks.
    pub network_id: NetworkId,
    /// The minimum suite of the device book.
    pub minimum_suite: u64,
}

impl Announcement {
    /// The device that announces its key. It is only a claim until [`Self::verify`] succeeds.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.device_id
    }

    /// Reads an announcement, without verifying it.
    ///
    /// # Errors
    /// If the bytes are malformed.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        reader.array_of(2)?;
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let network_id = NetworkId(reader.fixed()?);
        reader.key(&mut map, 2)?;
        let device_id = DeviceId(reader.fixed()?);
        reader.key(&mut map, 3)?;
        let suite = reader.uint()?;
        if !is_defined_suite(suite) {
            return Err(Error::UnsupportedSuite);
        }
        reader.key(&mut map, 4)?;
        let epoch = reader.uint()?;
        reader.key(&mut map, 5)?;
        let public_key = reader.fixed()?;
        reader.key(&mut map, 6)?;
        let not_after = reader.uint()?;
        reader.end(&map)?;
        let signature = reader.fixed()?;
        reader.finish()?;
        Ok(Self { network_id, device_id, suite, epoch, public_key, not_after, signature })
    }

    /// Returns the encoded announcement.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.array(2).encoded(&self.signed_part()).bytes(&self.signature);
        writer.into_bytes()
    }

    /// Checks the announcement with the identity key of the device it claims to come from, taken from the device book.
    /// The caller has already checked that this device is active.
    ///
    /// # Errors
    /// If the announcement is not acceptable.
    pub fn verify(&self, identity: IdentityPublicKey, policy: AnnouncementPolicy) -> Result<RecipientKey> {
        if self.network_id != policy.network_id {
            return Err(Error::WrongNetwork);
        }
        if identity.device_id() != self.device_id {
            return Err(Error::WrongDevice);
        }
        if self.suite < policy.minimum_suite {
            return Err(Error::UnsupportedSuite);
        }
        identity.verify(Context::ReceiveKey, &self.signed_part(), &self.signature)?;
        if envelope::is_weak(&self.public_key) {
            return Err(Error::InvalidKey);
        }
        let end_of_epoch = self.epoch.checked_add(1).and_then(|next| next.checked_mul(EPOCH_MS));
        let latest = end_of_epoch.and_then(|end| end.checked_add(MAX_LIFETIME_AFTER_EPOCH_MS));
        if latest.is_none_or(|latest| self.not_after > latest) {
            return Err(Error::InvalidLifetime);
        }
        Ok(RecipientKey {
            network_id: self.network_id,
            device_id: self.device_id,
            epoch: self.epoch,
            public_key: self.public_key,
            not_after: self.not_after,
        })
    }

    fn signed_part(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.map(6);
        writer.uint(1).bytes(self.network_id.as_bytes());
        writer.uint(2).bytes(self.device_id.as_bytes());
        writer.uint(3).uint(self.suite);
        writer.uint(4).uint(self.epoch);
        writer.uint(5).bytes(&self.public_key);
        writer.uint(6).uint(self.not_after);
        writer.into_bytes()
    }
}

/// A verified receive key of another device: the only thing an item can be encrypted to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipientKey {
    network_id: NetworkId,
    pub(crate) device_id: DeviceId,
    pub(crate) epoch: u64,
    pub(crate) public_key: [u8; 32],
    not_after: u64,
}

impl RecipientKey {
    /// The device that has the secret part.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.device_id
    }

    /// Chooses the key to use now for one device: the one of the current epoch, or else the most recent one that has
    /// not expired. Keys of later epochs are not used yet. `keys` may hold keys of several devices.
    #[must_use]
    pub fn choose(device: DeviceId, keys: &[Self], now: u64) -> Option<Self> {
        keys.iter().filter(|key| key.device_id == device && key.is_usable(now)).max_by_key(|key| key.epoch).copied()
    }

    /// Checks that the key can be used now, in this network.
    pub(crate) fn check(&self, network_id: NetworkId, now: u64) -> Result<()> {
        if self.network_id != network_id {
            Err(Error::WrongNetwork)
        } else if self.is_usable(now) {
            Ok(())
        } else {
            Err(Error::NoReceiveKey)
        }
    }

    fn is_usable(&self, now: u64) -> bool {
        self.epoch <= epoch_at(now) && now <= self.not_after
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::system_rng;

    const NETWORK: NetworkId = NetworkId([1; 16]);
    const POLICY: AnnouncementPolicy = AnnouncementPolicy { network_id: NETWORK, minimum_suite: SUITE_1 };
    const EPOCH: u64 = 20_000;

    fn announced(epoch: u64, not_after: u64) -> (IdentityKey, Announcement) {
        let mut rng = system_rng().unwrap();
        let identity = IdentityKey::generate(&mut rng);
        let announcement = ReceiveKey::generate(&mut rng, epoch, not_after).announce(&identity, NETWORK).unwrap();
        (identity, announcement)
    }

    #[test]
    fn epochs_are_utc_days() {
        assert_eq!(epoch_at(EPOCH_MS - 1), 0);
        assert_eq!(epoch_at(EPOCH_MS), 1);
        assert_eq!(expiry(10, 24), 13 * EPOCH_MS);
        assert_eq!(expiry(u64::MAX, u64::MAX), u64::MAX);
    }

    #[test]
    fn survives_encoding() {
        let (identity, announcement) = announced(EPOCH, expiry(EPOCH, 24));
        let decoded = Announcement::decode(&announcement.encode()).unwrap();
        assert_eq!(decoded, announcement);
        assert_eq!(decoded.verify(identity.public(), POLICY).unwrap().device_id(), identity.device_id());
    }

    #[test]
    fn refuses_what_is_not_acceptable() {
        let (identity, announcement) = announced(EPOCH, expiry(EPOCH, 168));
        let key = identity.public();
        announcement.verify(key, POLICY).unwrap(); // the longest retention is still accepted

        let other = IdentityKey::generate(&mut system_rng().unwrap()).public();
        assert!(matches!(announcement.verify(other, POLICY), Err(Error::WrongDevice)));
        let elsewhere = AnnouncementPolicy { network_id: NetworkId([2; 16]), ..POLICY };
        assert!(matches!(announcement.verify(key, elsewhere), Err(Error::WrongNetwork)));
        let stricter = AnnouncementPolicy { minimum_suite: 2, ..POLICY };
        assert!(matches!(announcement.verify(key, stricter), Err(Error::UnsupportedSuite)));
        let mut changed = announcement.clone();
        changed.public_key[0] ^= 1;
        assert!(matches!(changed.verify(key, POLICY), Err(Error::BadSignature)));

        // A key that nobody can encrypt to would block every item that includes this device.
        let mut weak = announcement.clone();
        weak.public_key = [0; 32];
        weak.signature = identity.sign(Context::ReceiveKey, &weak.signed_part());
        assert!(matches!(weak.verify(key, POLICY), Err(Error::InvalidKey)));

        for (epoch, not_after) in [(EPOCH, expiry(EPOCH, 168) + 1), (u64::MAX, 0)] {
            let (identity, announcement) = announced(epoch, not_after);
            assert!(matches!(announcement.verify(identity.public(), POLICY), Err(Error::InvalidLifetime)));
        }
    }

    #[test]
    fn chooses_the_current_key_then_the_most_recent_valid_one() {
        let device = DeviceId([1; 16]);
        let key = |epoch| RecipientKey {
            network_id: NETWORK,
            device_id: device,
            epoch,
            public_key: [0; 32],
            not_after: expiry(epoch, 24),
        };
        let now = EPOCH * EPOCH_MS + 5;
        let chosen = |epochs: &[u64]| {
            let mut keys: Vec<_> = epochs.iter().copied().map(key).collect();
            keys.push(RecipientKey { device_id: DeviceId([2; 16]), ..key(EPOCH) });
            RecipientKey::choose(device, &keys, now).map(|key| key.epoch)
        };
        assert_eq!(chosen(&[EPOCH - 1, EPOCH, EPOCH + 1]), Some(EPOCH));
        assert_eq!(chosen(&[EPOCH - 2, EPOCH - 1, EPOCH + 1]), Some(EPOCH - 1));
        assert_eq!(chosen(&[EPOCH - 4]), None); // expired
        assert_eq!(chosen(&[]), None);
    }

    #[test]
    fn debug_output_hides_the_secret() {
        let key = ReceiveKey::from_secret(1, 2, Zeroizing::new([0xab; 32]));
        let text = format!("{key:?}");
        assert!(text.contains("<redacted>") && !text.contains("171"));
    }
}
