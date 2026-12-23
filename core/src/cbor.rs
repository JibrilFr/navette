//! Strict deterministic CBOR (`docs/protocol.md` §1.1), limited to what the protocol uses: unsigned integers, byte
//! and text strings, arrays, maps with small integer keys, and `null`.
//!
//! The reader accepts exactly one encoding for each value: shortest-form integers and lengths, definite lengths, map
//! keys in ascending order. Everything else is refused while reading, so nothing has to be re-encoded to be checked.

const UINT: u8 = 0;
const BYTES: u8 = 2;
const TEXT: u8 = 3;
const ARRAY: u8 = 4;
const MAP: u8 = 5;
/// The single byte that encodes `null`.
const NULL: u8 = 0xf6;

/// Why some bytes are not a valid structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DecodeError {
    /// The data stops in the middle of a value.
    #[error("unexpected end")]
    UnexpectedEnd,
    /// The value has another type than the one expected here.
    #[error("unexpected type")]
    UnexpectedType,
    /// The value is not in the shortest form, or has an indefinite length.
    #[error("not in deterministic form")]
    NotDeterministic,
    /// A map key is missing, unknown, repeated or out of order.
    #[error("unexpected map key")]
    UnexpectedKey,
    /// An array, a string or a number is outside of what the protocol allows.
    #[error("value out of range")]
    OutOfRange,
    /// A list that must be sorted without duplicates is not.
    #[error("list not sorted")]
    NotSorted,
    /// A text is not valid UTF-8.
    #[error("invalid text")]
    InvalidText,
    /// There is something after the end of the structure.
    #[error("trailing bytes")]
    TrailingBytes,
}

type Result<T> = std::result::Result<T, DecodeError>;

/// Writes one structure. The caller writes map keys in ascending order.
#[derive(Default)]
pub struct Writer {
    out: Vec<u8>,
}

impl Writer {
    /// Starts an empty structure.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the encoded bytes.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.out
    }

    /// Writes an unsigned integer.
    pub fn uint(&mut self, value: u64) -> &mut Self {
        self.head(UINT, value)
    }

    /// Writes a byte string.
    pub fn bytes(&mut self, value: &[u8]) -> &mut Self {
        self.head(BYTES, length(value));
        self.out.extend_from_slice(value);
        self
    }

    /// Writes only the beginning of a byte string whose `length` bytes follow separately.
    pub fn bytes_head(&mut self, length: u64) -> &mut Self {
        self.head(BYTES, length)
    }

    /// Writes a text string.
    pub fn text(&mut self, value: &str) -> &mut Self {
        self.head(TEXT, length(value.as_bytes()));
        self.out.extend_from_slice(value.as_bytes());
        self
    }

    /// Starts an array of `items` values, written next.
    pub fn array(&mut self, items: usize) -> &mut Self {
        self.head(ARRAY, wide(items))
    }

    /// Starts a map of `pairs` keys and values, written next.
    pub fn map(&mut self, pairs: usize) -> &mut Self {
        self.head(MAP, wide(pairs))
    }

    /// Writes `null`.
    pub fn null(&mut self) -> &mut Self {
        self.out.push(NULL);
        self
    }

    /// Writes a value that is already encoded.
    pub fn encoded(&mut self, value: &[u8]) -> &mut Self {
        self.out.extend_from_slice(value);
        self
    }

    fn head(&mut self, major: u8, value: u64) -> &mut Self {
        let major = major << 5;
        let [.., b4, b5, b6, b7] = value.to_be_bytes();
        match value {
            0..=23 => self.out.push(major | b7),
            24..=0xff => self.out.extend_from_slice(&[major | 0x18, b7]),
            0x100..=0xffff => self.out.extend_from_slice(&[major | 0x19, b6, b7]),
            0x1_0000..=0xffff_ffff => self.out.extend_from_slice(&[major | 0x1a, b4, b5, b6, b7]),
            _ => {
                self.out.push(major | 0x1b);
                self.out.extend_from_slice(&value.to_be_bytes());
            }
        }
        self
    }
}

/// Reads one structure from bytes received from outside.
#[derive(Clone)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

/// The part of a map that has not been read yet.
pub struct MapReader {
    remaining: u64,
}

impl<'a> Reader<'a> {
    /// Starts reading `input`.
    #[must_use]
    pub fn new(input: &'a [u8]) -> Self {
        Self { rest: input }
    }

    /// Returns what has not been read yet.
    #[must_use]
    pub fn rest(&self) -> &'a [u8] {
        self.rest
    }

    /// Checks that everything was read.
    ///
    /// # Errors
    /// If bytes remain.
    pub fn finish(self) -> Result<()> {
        if self.rest.is_empty() { Ok(()) } else { Err(DecodeError::TrailingBytes) }
    }

    /// Reads an unsigned integer.
    ///
    /// # Errors
    /// If the next value is not a valid unsigned integer.
    pub fn uint(&mut self) -> Result<u64> {
        self.head(UINT)
    }

    /// Reads a byte string.
    ///
    /// # Errors
    /// If the next value is not a complete byte string.
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let length = self.head(BYTES)?;
        self.take(length)
    }

    /// Reads the beginning of a byte string, and returns its length. Its bytes come next in [`Self::rest`].
    ///
    /// # Errors
    /// If the next value is not a byte string.
    pub fn bytes_head(&mut self) -> Result<u64> {
        self.head(BYTES)
    }

    /// Reads a byte string of exactly `N` bytes.
    ///
    /// # Errors
    /// If the next value is not a byte string of that length.
    pub fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.bytes()?.try_into().map_err(|_| DecodeError::OutOfRange)
    }

    /// Reads a text string.
    ///
    /// # Errors
    /// If the next value is not a complete and valid text.
    pub fn text(&mut self) -> Result<&'a str> {
        let length = self.head(TEXT)?;
        std::str::from_utf8(self.take(length)?).map_err(|_| DecodeError::InvalidText)
    }

    /// Reads `null` if it comes next, and tells whether it did.
    pub fn take_null(&mut self) -> bool {
        match self.rest.split_first() {
            Some((&NULL, rest)) => {
                self.rest = rest;
                true
            }
            _ => false,
        }
    }

    /// Reads the beginning of an array, and returns its number of items. That number never exceeds the remaining
    /// bytes, so it is safe to reserve memory for it.
    ///
    /// # Errors
    /// If the next value is not an array, or cannot be complete.
    pub fn array(&mut self) -> Result<usize> {
        let items = usize::try_from(self.head(ARRAY)?).map_err(|_| DecodeError::OutOfRange)?;
        if items > self.rest.len() { Err(DecodeError::UnexpectedEnd) } else { Ok(items) }
    }

    /// Reads the beginning of an array whose items are read separately, and returns their number. Nothing says that
    /// they are there: no memory may be reserved for them.
    ///
    /// # Errors
    /// If the next value is not an array.
    pub fn array_head(&mut self) -> Result<u64> {
        self.head(ARRAY)
    }

    /// Reads the beginning of an array that must have exactly `items` items.
    ///
    /// # Errors
    /// If the next value is not an array of that length.
    pub fn array_of(&mut self, items: usize) -> Result<()> {
        if self.array()? == items { Ok(()) } else { Err(DecodeError::OutOfRange) }
    }

    /// Reads the beginning of a map, whose keys are then read with [`Self::key`] and [`Self::optional_key`], in
    /// ascending order, and which ends with [`Self::end`].
    ///
    /// # Errors
    /// If the next value is not a map.
    pub fn map(&mut self) -> Result<MapReader> {
        Ok(MapReader { remaining: self.head(MAP)? })
    }

    /// Reads the key `key`, which must come next. Its value comes after it.
    ///
    /// # Errors
    /// If another key, or nothing, comes next.
    pub fn key(&mut self, map: &mut MapReader, key: u64) -> Result<()> {
        if self.optional_key(map, key)? { Ok(()) } else { Err(DecodeError::UnexpectedKey) }
    }

    /// Reads the key `key` if it comes next, and tells whether it did.
    ///
    /// # Errors
    /// If what comes next is not a valid key.
    pub fn optional_key(&mut self, map: &mut MapReader, key: u64) -> Result<bool> {
        let Some(remaining) = map.remaining.checked_sub(1) else {
            return Ok(false);
        };
        let mut ahead = self.clone();
        if ahead.uint()? != key {
            return Ok(false);
        }
        *self = ahead;
        map.remaining = remaining;
        Ok(true)
    }

    /// Reads any complete value, and returns its bytes. Only the forms used by the protocol are accepted. The order of
    /// the keys of a map is not checked: whoever decodes the bytes does it.
    ///
    /// # Errors
    /// If the next value is not complete, or uses another form.
    pub fn item(&mut self) -> Result<&'a [u8]> {
        let start = self.rest;
        let mut values: u64 = 1;
        while let Some(left) = values.checked_sub(1) {
            values = left;
            let major = self.rest.first().ok_or(DecodeError::UnexpectedEnd)? >> 5;
            match major {
                UINT => {
                    self.head(UINT)?;
                }
                BYTES => {
                    self.bytes()?;
                }
                TEXT => {
                    self.text()?;
                }
                ARRAY => values = values.checked_add(self.head(ARRAY)?).ok_or(DecodeError::OutOfRange)?,
                MAP => {
                    let nested = self.head(MAP)?.checked_mul(2).ok_or(DecodeError::OutOfRange)?;
                    values = values.checked_add(nested).ok_or(DecodeError::OutOfRange)?;
                }
                _ if self.take_null() => {}
                _ => return Err(DecodeError::UnexpectedType),
            }
        }
        let length = start.len().saturating_sub(self.rest.len());
        start.get(..length).ok_or(DecodeError::UnexpectedEnd)
    }

    /// Skips the keys that a later version added after `last`, the last key known here.
    ///
    /// # Errors
    /// If a key is repeated or out of order, or if a value is not complete.
    pub fn skip_later_keys(&mut self, map: &mut MapReader, last: u64) -> Result<()> {
        let mut last = last;
        while let Some(remaining) = map.remaining.checked_sub(1) {
            let key = self.uint()?;
            if key <= last {
                return Err(DecodeError::UnexpectedKey);
            }
            self.item()?;
            (last, map.remaining) = (key, remaining);
        }
        Ok(())
    }

    /// Checks that the map has no other key.
    ///
    /// # Errors
    /// If a key remains: it is unknown, repeated or out of order.
    pub fn end(&self, map: &MapReader) -> Result<()> {
        if map.remaining == 0 { Ok(()) } else { Err(DecodeError::UnexpectedKey) }
    }

    fn take(&mut self, length: u64) -> Result<&'a [u8]> {
        let length = usize::try_from(length).map_err(|_| DecodeError::UnexpectedEnd)?;
        let (taken, rest) = self.rest.split_at_checked(length).ok_or(DecodeError::UnexpectedEnd)?;
        self.rest = rest;
        Ok(taken)
    }

    fn head(&mut self, major: u8) -> Result<u64> {
        let (&first, rest) = self.rest.split_first().ok_or(DecodeError::UnexpectedEnd)?;
        if first >> 5 != major {
            return Err(DecodeError::UnexpectedType);
        }
        self.rest = rest;
        let (value, smallest) = match first & 0x1f {
            small @ 0..=23 => (u64::from(small), 0),
            24 => (u64::from(u8::from_be_bytes(self.argument()?)), 24),
            25 => (u64::from(u16::from_be_bytes(self.argument()?)), 0x100),
            26 => (u64::from(u32::from_be_bytes(self.argument()?)), 0x1_0000),
            27 => (u64::from_be_bytes(self.argument()?), 0x1_0000_0000),
            _ => return Err(DecodeError::NotDeterministic),
        };
        if value < smallest { Err(DecodeError::NotDeterministic) } else { Ok(value) }
    }

    fn argument<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (argument, rest) = self.rest.split_first_chunk().ok_or(DecodeError::UnexpectedEnd)?;
        self.rest = rest;
        Ok(*argument)
    }
}

/// Converts a length in memory to 64 bits. It always fits: no supported platform has wider addresses.
pub(crate) fn wide(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

fn length(value: &[u8]) -> u64 {
    wide(value.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_value_can_be_taken() {
        let mut writer = Writer::new();
        writer.map(2).uint(1).array(3).uint(500).bytes(b"abc").null().uint(2).text("d");
        let value = writer.into_bytes();
        let bytes = [value.as_slice(), &[7]].concat();
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.item(), Ok(value.as_slice()));
        assert_eq!(reader.uint(), Ok(7));
        for end in 0..value.len() {
            assert_eq!(Reader::new(&value[..end]).item(), Err(DecodeError::UnexpectedEnd));
        }
        for refused in [&[0xf5][..], &[0x20], &[0x81, 0xf5], &[0xc0, 0], &[0x9f]] {
            assert!(Reader::new(refused).item().is_err());
        }
    }

    #[test]
    fn writes_the_examples_of_rfc_8949() {
        let cases: [(u64, &[u8]); 9] = [
            (0, &[0x00]),
            (23, &[0x17]),
            (24, &[0x18, 0x18]),
            (100, &[0x18, 0x64]),
            (1000, &[0x19, 0x03, 0xe8]),
            (1_000_000, &[0x1a, 0x00, 0x0f, 0x42, 0x40]),
            (0xffff_ffff, &[0x1a, 0xff, 0xff, 0xff, 0xff]),
            (1_000_000_000_000, &[0x1b, 0x00, 0x00, 0x00, 0xe8, 0xd4, 0xa5, 0x10, 0x00]),
            (u64::MAX, &[0x1b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]),
        ];
        for (value, expected) in cases {
            let mut writer = Writer::new();
            writer.uint(value);
            let bytes = writer.into_bytes();
            assert_eq!(bytes, expected);
            assert_eq!(Reader::new(&bytes).uint(), Ok(value));
        }
    }

    #[test]
    fn refuses_what_is_not_deterministic() {
        // 23 on two bytes, 255 on three, 65535 on five, an indefinite byte string.
        for bytes in [&[0x18, 0x17][..], &[0x19, 0x00, 0xff], &[0x1a, 0x00, 0x00, 0xff, 0xff], &[0x5f, 0xff]] {
            let mut reader = Reader::new(bytes);
            let result = if bytes[0] >> 5 == BYTES { reader.bytes().map(|_| 0) } else { reader.uint() };
            assert_eq!(result, Err(DecodeError::NotDeterministic));
        }
    }

    #[test]
    fn refuses_other_types_and_incomplete_data() {
        assert_eq!(Reader::new(&[0xf9, 0x3c, 0x00]).uint(), Err(DecodeError::UnexpectedType)); // 1.0
        assert_eq!(Reader::new(&[0xc0, 0x00]).uint(), Err(DecodeError::UnexpectedType)); // a tag
        assert_eq!(Reader::new(&[]).uint(), Err(DecodeError::UnexpectedEnd));
        assert_eq!(Reader::new(&[0x43, 1, 2]).bytes(), Err(DecodeError::UnexpectedEnd));
        assert_eq!(Reader::new(&[0x61, 0xff]).text(), Err(DecodeError::InvalidText));
        // An array that announces 2^32 items without having them.
        assert_eq!(Reader::new(&[0x9b, 0, 0, 0, 1, 0, 0, 0, 0]).array(), Err(DecodeError::UnexpectedEnd));
    }

    fn read_map(bytes: &[u8]) -> Result<(u64, Option<u64>)> {
        let mut reader = Reader::new(bytes);
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let first = reader.uint()?;
        let second = if reader.optional_key(&mut map, 2)? { Some(reader.uint()?) } else { None };
        reader.end(&map)?;
        reader.finish()?;
        Ok((first, second))
    }

    #[test]
    fn later_keys_can_be_skipped() {
        let read = |bytes: &[u8]| {
            let mut reader = Reader::new(bytes);
            let mut map = reader.map()?;
            reader.key(&mut map, 1)?;
            let first = reader.uint()?;
            reader.skip_later_keys(&mut map, 2)?;
            reader.finish().map(|()| first)
        };
        assert_eq!(read(&[0xa1, 1, 10]), Ok(10));
        assert_eq!(read(&[0xa3, 1, 10, 3, 0x81, 0x61, b'a', 5, 0xa1, 1, 2]), Ok(10));
        // A known key that is not at its place, repeated keys, and an incomplete value.
        assert_eq!(read(&[0xa2, 1, 10, 2, 0]), Err(DecodeError::UnexpectedKey));
        assert_eq!(read(&[0xa3, 1, 10, 3, 0, 3, 0]), Err(DecodeError::UnexpectedKey));
        assert_eq!(read(&[0xa2, 1, 10, 3, 0x42, 0]), Err(DecodeError::UnexpectedEnd));
    }

    #[test]
    fn reads_map_keys_in_order_only() {
        assert_eq!(read_map(&[0xa2, 1, 10, 2, 11]), Ok((10, Some(11))));
        assert_eq!(read_map(&[0xa1, 1, 10]), Ok((10, None)));
        assert_eq!(read_map(&[0xa2, 2, 11, 1, 10]), Err(DecodeError::UnexpectedKey)); // out of order
        assert_eq!(read_map(&[0xa2, 1, 10, 1, 11]), Err(DecodeError::UnexpectedKey)); // repeated
        assert_eq!(read_map(&[0xa2, 1, 10, 3, 11]), Err(DecodeError::UnexpectedKey)); // unknown
        assert_eq!(read_map(&[0xa0]), Err(DecodeError::UnexpectedKey)); // missing
        assert_eq!(read_map(&[0xa1, 1, 10, 0]), Err(DecodeError::TrailingBytes));
    }
}
