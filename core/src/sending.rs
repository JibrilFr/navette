//! Encrypting a text, an image or a file for some devices (`docs/protocol.md` §5.1 to §5.4).

use crate::cbor::wide;
use crate::content::Description;
use crate::hash::hasher;
use crate::id::{BookHead, ItemId, NetworkId};
use crate::item::{Envelope, Header, MAX_RECIPIENTS, PADDING_MARKER, SealedItem};
use crate::padding::padded_len;
use crate::receive_key::RecipientKey;
use crate::sign::IdentityKey;
use crate::stream::{ContentKey, Layout, key_commitment};
use crate::{Error, Result, SUITE_1, envelope, rng};
use rand_core::CryptoRng;
use sha2::Digest as _;
use std::io::{self, Read};
use zeroize::Zeroizing;

/// What is needed to seal an item, besides its content.
#[derive(Clone, Copy, Debug)]
pub struct Outgoing<'a> {
    /// The identity of this device.
    pub sender: &'a IdentityKey,
    /// The network of this device.
    pub network_id: NetworkId,
    /// What this device knows of the device book.
    pub book_head: BookHead,
    /// Now (Unix time in milliseconds).
    pub created_at: u64,
    /// One verified key for each recipient, from [`RecipientKey::choose`].
    pub recipients: &'a [RecipientKey],
    /// The kind of item and what goes with it.
    pub description: &'a Description,
}

/// Encrypts `length` bytes read from `content` for the recipients, and gives each encrypted chunk, in order, to
/// `sink`. The chunks are not kept in memory, so a file of any size can be sent.
///
/// The sealed item comes last because it is signed over all the chunks, but it travels before them.
///
/// # Errors
/// If the recipients or the description are not valid, if a receive key is of another network, expired or not usable
/// yet, if `content` does not have exactly `length` bytes (a file that
/// changes while it is read), or if reading or `sink` fails.
pub fn seal(
    rng: &mut impl CryptoRng,
    outgoing: &Outgoing<'_>,
    length: u64,
    content: &mut impl Read,
    sink: &mut impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<SealedItem> {
    let recipients = sorted(outgoing.recipients)?;
    for recipient in &recipients {
        recipient.check(outgoing.network_id, outgoing.created_at)?;
    }
    let prefix = outgoing.description.encode_prefix(length)?;
    let used = wide(prefix.len()).checked_add(length).and_then(|used| used.checked_add(1)).ok_or(Error::TooLarge)?;
    let layout = Layout::new(padded_len(used).ok_or(Error::TooLarge)?)?;

    let key: ContentKey = Zeroizing::new(rng::random(rng));
    let mut header = Header {
        suite: SUITE_1,
        item_id: ItemId(rng::random(rng)),
        network_id: outgoing.network_id,
        sender: outgoing.sender.device_id(),
        created_at: outgoing.created_at,
        book_head: outgoing.book_head,
        key_commitment: key_commitment(&key),
        nonce_prefix: rng::random(rng),
        layout,
        ciphertext_digest: [0; 32],
    };

    // The plaintext: the description, the content, the marker, then zeros that are cut at the padded length.
    let mut exact = ExactReader { inner: content, left: length };
    let mut plaintext = prefix.as_slice().chain(&mut exact).chain(&[PADDING_MARKER][..]).chain(io::repeat(0));
    let cipher = header.cipher(&key);
    let mut digest = hasher("ciphertext");
    for index in 0..layout.chunk_count {
        let chunk_len = layout.chunk_len(index).ok_or(Error::InvalidLength)?;
        let mut chunk = Zeroizing::new(vec![0; usize::try_from(chunk_len).map_err(|_| Error::TooLarge)?]);
        plaintext.read_exact(&mut chunk)?;
        let sealed = cipher.seal(index, &chunk)?;
        digest.update(&sealed);
        sink(&sealed)?;
    }
    exact.expect_end()?;
    header.ciphertext_digest = digest.finalize().into();

    let envelopes = wrap_key(rng, &header, &key, &recipients)?;
    Ok(SealedItem::sign(header, envelopes, outgoing.sender))
}

/// Sorts the recipients, and checks that there is at least one, not too many, and none twice.
fn sorted(recipients: &[RecipientKey]) -> Result<Vec<RecipientKey>> {
    let mut recipients = recipients.to_vec();
    recipients.sort_by_key(RecipientKey::device_id);
    let repeated = recipients.windows(2).any(|pair| matches!(pair, [a, b] if a.device_id() == b.device_id()));
    if recipients.is_empty() || recipients.len() > MAX_RECIPIENTS || repeated {
        Err(Error::InvalidRecipients)
    } else {
        Ok(recipients)
    }
}

/// Makes one envelope for each recipient.
pub(crate) fn wrap_key(
    rng: &mut impl CryptoRng,
    header: &Header,
    key: &ContentKey,
    recipients: &[RecipientKey],
) -> Result<Vec<Envelope>> {
    let aad = header.envelope_aad();
    let mut envelopes = Vec::with_capacity(recipients.len());
    for recipient in recipients {
        let info = header.envelope_info(recipient.device_id, recipient.epoch);
        let sealed = envelope::seal(rng, &recipient.public_key, &info, &aad, key.as_slice())?;
        envelopes.push(Envelope {
            recipient: recipient.device_id,
            epoch: recipient.epoch,
            encapsulated: sealed.encapsulated,
            wrapped_key: sealed.ciphertext.try_into().map_err(|_| Error::Encryption)?,
        });
    }
    Ok(envelopes)
}

/// Reads exactly the announced number of bytes, and fails if there are fewer.
struct ExactReader<'a, R> {
    inner: &'a mut R,
    left: u64,
}

impl<R: Read> ExactReader<'_, R> {
    /// Checks that the content has nothing more than what was announced.
    fn expect_end(&mut self) -> Result<()> {
        let mut extra = [0];
        loop {
            match self.inner.read(&mut extra) {
                Ok(0) => return Ok(()),
                Ok(_) => return Err(Error::InvalidLength),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}

impl<R: Read> Read for ExactReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 || buffer.is_empty() {
            return Ok(0);
        }
        let read = self.inner.by_ref().take(self.left).read(buffer)?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left = self.left.saturating_sub(wide(read));
        Ok(read)
    }
}
