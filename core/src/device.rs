//! The keys of a device and what the device book says about it (`docs/protocol.md` §3.1 and §4.2).

use crate::cbor::{Reader, Writer};
use crate::id::DeviceId;
use crate::sign::{Context, IdentityKey, IdentityPublicKey, Signature};
use crate::{Error, Result, envelope, rng};
use rand_core::CryptoRng;
use std::fmt;
use zeroize::Zeroizing;

/// The longest name of a device, in Unicode scalar values.
pub const MAX_NAME_CHARS: usize = 64;

/// What a device is, to choose its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    /// A phone.
    Phone,
    /// A tablet.
    Tablet,
    /// A laptop.
    Laptop,
    /// A desktop computer.
    Desktop,
    /// Anything else.
    Other,
}

impl DeviceKind {
    fn code(self) -> u64 {
        match self {
            Self::Phone => 0,
            Self::Tablet => 1,
            Self::Laptop => 2,
            Self::Desktop => 3,
            Self::Other => 4,
        }
    }

    fn from_code(code: u64) -> Option<Self> {
        [Self::Phone, Self::Tablet, Self::Laptop, Self::Desktop, Self::Other]
            .into_iter()
            .find(|kind| kind.code() == code)
    }
}

/// Checks the name of a device: 1 to 64 Unicode scalar values.
pub(crate) fn check_name(name: &str) -> Result<()> {
    if (1..=MAX_NAME_CHARS).contains(&name.chars().count()) {
        Ok(())
    } else {
        Err(Error::InvalidEntry("name too short or too long"))
    }
}

/// The long-lived secret keys of a device. They are erased from memory when dropped.
pub struct DeviceKeys {
    identity: IdentityKey,
    local: Zeroizing<[u8; 32]>,
    wrap: Zeroizing<[u8; 32]>,
}

impl DeviceKeys {
    /// Creates the keys of a new device.
    pub fn generate(rng: &mut impl CryptoRng) -> Self {
        Self {
            identity: IdentityKey::generate(rng),
            local: Zeroizing::new(rng::random(rng)),
            wrap: Zeroizing::new(rng::random(rng)),
        }
    }

    /// Restores the keys from the platform's protected storage: the identity seed, the local key and the wrap key.
    #[must_use]
    pub fn from_secrets(identity: &[u8; 32], local: Zeroizing<[u8; 32]>, wrap: Zeroizing<[u8; 32]>) -> Self {
        Self { identity: IdentityKey::from_seed(identity), local, wrap }
    }

    /// The identity key (`IK`), which signs.
    #[must_use]
    pub fn identity(&self) -> &IdentityKey {
        &self.identity
    }

    /// The secret local key (`LK`), for Noise only.
    #[must_use]
    pub fn local(&self) -> &Zeroizing<[u8; 32]> {
        &self.local
    }

    /// The secret wrap key (`WK`), which receives group secrets.
    #[must_use]
    pub fn wrap(&self) -> &Zeroizing<[u8; 32]> {
        &self.wrap
    }

    /// The identifier of the device.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.identity.device_id()
    }

    /// What the device book will say about this device.
    ///
    /// # Errors
    /// If the name is empty or too long.
    pub fn record(&self, kind: DeviceKind, name: &str) -> Result<DeviceRecord> {
        check_name(name)?;
        let mut record = DeviceRecord {
            identity: self.identity.public(),
            local: envelope::public_key(&self.local)?,
            wrap: envelope::public_key(&self.wrap)?,
            kind,
            proof: [0; 64],
            name: Some(name.to_owned()),
        };
        record.proof = self.identity.sign(Context::Device, &record.signed_part());
        Ok(record)
    }
}

impl fmt::Debug for DeviceKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceKeys({:?}, <redacted>)", self.device_id())
    }
}

/// The public keys, kind and name of a device, as an entry of the device book gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRecord {
    pub(crate) identity: IdentityPublicKey,
    pub(crate) local: [u8; 32],
    pub(crate) wrap: [u8; 32],
    pub(crate) kind: DeviceKind,
    /// The signature of the device itself, so that nobody can give it other keys.
    pub(crate) proof: Signature,
    /// Absent in resets only, whose content travels unencrypted.
    pub(crate) name: Option<String>,
}

impl DeviceRecord {
    /// The identifier of the device.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.identity.device_id()
    }

    /// The public identity key.
    #[must_use]
    pub fn identity(&self) -> IdentityPublicKey {
        self.identity
    }

    /// The public local key, that of Noise.
    #[must_use]
    pub fn local(&self) -> &[u8; 32] {
        &self.local
    }

    /// What the device is.
    #[must_use]
    pub fn kind(&self) -> DeviceKind {
        self.kind
    }

    /// The name of the device, unless it comes from a reset.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Tells whether two records have the same keys.
    pub(crate) fn same_keys(&self, other: &Self) -> bool {
        (self.identity, self.local, self.wrap) == (other.identity, other.local, other.wrap)
    }

    /// The same record without its name.
    pub(crate) fn without_name(&self) -> Self {
        Self { name: None, ..self.clone() }
    }

    pub(crate) fn write(&self, writer: &mut Writer) {
        writer.map(if self.name.is_some() { 7 } else { 6 });
        self.write_keys(writer);
        writer.uint(6).bytes(&self.proof);
        if let Some(name) = &self.name {
            writer.uint(7).text(name);
        }
    }

    fn write_keys(&self, writer: &mut Writer) {
        writer.uint(1).bytes(self.device_id().as_bytes());
        writer.uint(2).bytes(&self.identity.to_bytes());
        writer.uint(3).bytes(&self.local);
        writer.uint(4).bytes(&self.wrap);
        writer.uint(5).uint(self.kind.code());
    }

    /// What the device signs: everything but its name, which others can change.
    fn signed_part(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.map(5);
        self.write_keys(&mut writer);
        writer.into_bytes()
    }

    /// Reads a record and checks its keys.
    pub(crate) fn read(reader: &mut Reader<'_>, named: bool) -> Result<Self> {
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let device_id = DeviceId(reader.fixed()?);
        reader.key(&mut map, 2)?;
        let identity = IdentityPublicKey::from_bytes(&reader.fixed()?)?;
        reader.key(&mut map, 3)?;
        let local = reader.fixed()?;
        reader.key(&mut map, 4)?;
        let wrap = reader.fixed()?;
        reader.key(&mut map, 5)?;
        let kind = DeviceKind::from_code(reader.uint()?).ok_or(Error::InvalidEntry("unknown kind of device"))?;
        reader.key(&mut map, 6)?;
        let proof = reader.fixed()?;
        let name = if named {
            reader.key(&mut map, 7)?;
            let name = reader.text()?;
            check_name(name)?;
            Some(name.to_owned())
        } else {
            None
        };
        reader.end(&map)?;
        if identity.device_id() != device_id {
            return Err(Error::WrongDevice);
        }
        if envelope::is_weak(&local) || envelope::is_weak(&wrap) {
            return Err(Error::InvalidKey);
        }
        let record = Self { identity, local, wrap, kind, proof, name };
        identity.verify(Context::Device, &record.signed_part(), &proof)?;
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::system_rng;

    #[test]
    fn records_survive_encoding_and_refuse_bad_keys() {
        let keys = DeviceKeys::generate(&mut system_rng().unwrap());
        let record = keys.record(DeviceKind::Laptop, "Été 💻").unwrap();
        let read = |record: &DeviceRecord, named| {
            let mut writer = Writer::new();
            record.write(&mut writer);
            let bytes = writer.into_bytes();
            let mut reader = Reader::new(&bytes);
            DeviceRecord::read(&mut reader, named)
        };
        assert_eq!(read(&record, true).unwrap(), record);
        assert_eq!(read(&record.without_name(), false).unwrap(), record.without_name());
        assert!(read(&record, false).is_err());
        assert!(read(&record.without_name(), true).is_err());
        for (local, wrap) in [([0; 32], record.wrap), (record.local, [0; 32])] {
            assert!(matches!(read(&DeviceRecord { local, wrap, ..record.clone() }, true), Err(Error::InvalidKey)));
        }
        // Another device cannot give it other keys.
        let other = DeviceKeys::generate(&mut system_rng().unwrap()).record(DeviceKind::Laptop, "x").unwrap();
        for (local, wrap) in [(other.local, record.wrap), (record.local, other.wrap)] {
            assert!(matches!(read(&DeviceRecord { local, wrap, ..record.clone() }, true), Err(Error::BadSignature)));
        }
    }

    #[test]
    fn names_have_1_to_64_characters() {
        let keys = DeviceKeys::generate(&mut system_rng().unwrap());
        assert!(keys.record(DeviceKind::Phone, "").is_err());
        keys.record(DeviceKind::Phone, &"é".repeat(64)).unwrap();
        assert!(keys.record(DeviceKind::Phone, &"é".repeat(65)).is_err());
    }

    #[test]
    fn debug_output_hides_the_secrets() {
        let keys = DeviceKeys::from_secrets(&[0xab; 32], Zeroizing::new([0xab; 32]), Zeroizing::new([0xab; 32]));
        let text = format!("{keys:?}");
        assert!(text.contains("<redacted>") && !text.contains("171"));
    }
}
