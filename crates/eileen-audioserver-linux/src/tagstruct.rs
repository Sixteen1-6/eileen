//! The tagged values a packet's payload is made of, as `PulseAudio` 17.0's
//! `pulsecore/tagstruct.c` reads and writes them: each value is a one-byte tag and its bytes, with
//! integers big-endian. [`Reader`] reads them from a payload the server sent, which can carry other
//! apps' text (client names, stream properties), so every length is checked against the bytes
//! left before anything is taken, a channel map or volume holds at most [`MAX_CHANNELS`], and a
//! property at most [`MAX_PROPERTY`] bytes. [`Writer`] writes them.
//!
//! The tags are the ones the handshake, the server's information, the lists and the streams use;
//! a timeval, a single volume and a format info (`T`, `V`, `f`) join when a reply is read as far
//! as them, and until then read as an unknown tag.

/// The most channels a channel map or a volume holds: `PulseAudio`'s `PA_CHANNELS_MAX`.
pub const MAX_CHANNELS: usize = 32;

/// The longest property value: `PulseAudio`'s `MAX_TAG_SIZE`, which `pipewire-pulse` keeps.
pub const MAX_PROPERTY: u32 = 64 * 1024;

const STRING: u8 = b't';
const NULL_STRING: u8 = b'N';
const U32: u8 = b'L';
const U8: u8 = b'B';
const U64: u8 = b'R';
const S64: u8 = b'r';
const SAMPLE_SPEC: u8 = b'a';
const ARBITRARY: u8 = b'x';
const TRUE: u8 = b'1';
const FALSE: u8 = b'0';
const USEC: u8 = b'U';
const CHANNEL_MAP: u8 = b'm';
const CVOLUME: u8 = b'v';
const PROPLIST: u8 = b'P';

/// One tagged value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `B`: a byte.
    U8(u8),
    /// `L`: a 32-bit integer: indexes, tags, commands, error codes.
    U32(u32),
    /// `R`: a 64-bit integer.
    U64(u64),
    /// `r`: a signed 64-bit integer.
    S64(i64),
    /// `U`: microseconds, as latencies are given.
    Usec(u64),
    /// `1` or `0`.
    Bool(bool),
    /// `t`, UTF-8 ended by a NUL, or `N`, no string.
    String(Option<String>),
    /// `x`: bytes with their length before them.
    Arbitrary(Vec<u8>),
    /// `a`: a sample format, a channel count and a rate.
    SampleSpec(SampleSpec),
    /// `m`: each channel's position.
    ChannelMap(Vec<u8>),
    /// `v`: each channel's volume.
    Cvolume(Vec<u32>),
    /// `P`: a property list.
    Proplist(Proplist),
}

/// A sample format (`PulseAudio`'s `pa_sample_format_t`, 3 for signed 16-bit little-endian), a
/// channel count and a rate in hertz, as the server sent them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleSpec {
    /// The sample format's number.
    pub format: u8,
    /// How many channels.
    pub channels: u8,
    /// Samples per second.
    pub rate: u32,
}

/// A property list: keys and their values in the order the server sent them. A value is bytes;
/// a text value ends with a NUL, as `PulseAudio`'s `pa_proplist_sets` writes one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proplist(Vec<(String, Vec<u8>)>);

impl Proplist {
    /// An empty list.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Adds `key` with the text `value`, as `pa_proplist_sets` stores it: its bytes and a NUL.
    pub fn set_text(&mut self, key: &str, value: &str) {
        let mut bytes = value.as_bytes().to_vec();
        bytes.push(0);
        self.0.retain(|(have, _)| have != key);
        self.0.push((key.to_owned(), bytes));
    }

    /// The text of `key`'s last entry, as `pa_proplist_gets` reads it: UTF-8 ended by its one
    /// NUL. `None` when the key is missing or its value is not such text.
    #[must_use]
    pub fn text(&self, key: &str) -> Option<&str> {
        let (_, value) = self.0.iter().rev().find(|(have, _)| have == key)?;
        let text = value.strip_suffix(&[0])?;
        std::str::from_utf8(text).ok().filter(|text| !text.contains('\0'))
    }

    /// Every entry, in order.
    #[must_use]
    pub fn entries(&self) -> &[(String, Vec<u8>)] {
        &self.0
    }
}

/// Why a payload does not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TagError {
    /// The payload ends inside a value.
    #[error("the payload ends inside a value")]
    Truncated,
    /// A tag this reader does not know.
    #[error("unknown tag {0:#04x}")]
    UnknownTag(u8),
    /// Another tag than the one the reply has at this place.
    #[error("expected {expected}, found tag {found:#04x}")]
    Unexpected {
        /// What the reply has here.
        expected: &'static str,
        /// The tag found.
        found: u8,
    },
    /// A string that is not UTF-8.
    #[error("a string is not UTF-8")]
    NotUtf8,
    /// A channel map or a volume of more than [`MAX_CHANNELS`].
    #[error("{0} channels, over 32")]
    TooManyChannels(u8),
    /// A property whose key is empty or not ASCII, which `pa_proplist_key_valid` refuses, or
    /// whose two lengths differ, or whose value is over [`MAX_PROPERTY`].
    #[error("a property that is not valid")]
    BadProperty,
    /// Bytes after the reply's last value.
    #[error("bytes left after the last value")]
    Trailing,
    /// The null string where the reply always has text, such as a device's name.
    #[error("{0} is the null string")]
    Missing(&'static str),
}

/// Reads values from the front of a payload.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// A reader of `payload`.
    #[must_use]
    pub const fn new(payload: &'a [u8]) -> Self {
        Self { rest: payload }
    }

    /// The bytes not read yet.
    #[must_use]
    pub const fn rest(&self) -> &'a [u8] {
        self.rest
    }

    /// `Ok` when every byte has been read, as the end of a reply must be.
    pub const fn end(&self) -> Result<(), TagError> {
        if self.rest.is_empty() { Ok(()) } else { Err(TagError::Trailing) }
    }

    /// The next value, whatever its tag.
    pub fn value(&mut self) -> Result<Value, TagError> {
        Ok(match self.byte()? {
            U8 => Value::U8(self.byte()?),
            U32 => Value::U32(u32::from_be_bytes(self.array()?)),
            U64 => Value::U64(u64::from_be_bytes(self.array()?)),
            S64 => Value::S64(i64::from_be_bytes(self.array()?)),
            USEC => Value::Usec(u64::from_be_bytes(self.array()?)),
            TRUE => Value::Bool(true),
            FALSE => Value::Bool(false),
            NULL_STRING => Value::String(None),
            STRING => Value::String(Some(self.text()?)),
            ARBITRARY => Value::Arbitrary(self.sized()?.to_vec()),
            SAMPLE_SPEC => Value::SampleSpec(self.sample_spec_after_tag()?),
            CHANNEL_MAP => Value::ChannelMap(self.channel_map_after_tag()?),
            CVOLUME => Value::Cvolume(self.cvolume_after_tag()?),
            PROPLIST => Value::Proplist(self.proplist()?),
            other => return Err(TagError::UnknownTag(other)),
        })
    }

    /// The next value, which must be a `u32`.
    pub fn u32(&mut self) -> Result<u32, TagError> {
        self.tag(U32, "a u32")?;
        self.array().map(u32::from_be_bytes)
    }

    /// The next value, which must be a string or the null string, `None`.
    pub fn string(&mut self) -> Result<Option<String>, TagError> {
        match self.byte()? {
            NULL_STRING => Ok(None),
            STRING => self.text().map(Some),
            found => Err(TagError::Unexpected { expected: "a string", found }),
        }
    }

    /// The next value, which must be a boolean.
    pub fn boolean(&mut self) -> Result<bool, TagError> {
        match self.byte()? {
            TRUE => Ok(true),
            FALSE => Ok(false),
            found => Err(TagError::Unexpected { expected: "a boolean", found }),
        }
    }

    /// The next value, which must be a sample spec.
    pub fn sample_spec(&mut self) -> Result<SampleSpec, TagError> {
        self.tag(SAMPLE_SPEC, "a sample spec")?;
        self.sample_spec_after_tag()
    }

    /// The next value, which must be a channel map: each channel's position.
    pub fn channel_map(&mut self) -> Result<Vec<u8>, TagError> {
        self.tag(CHANNEL_MAP, "a channel map")?;
        self.channel_map_after_tag()
    }

    /// The next value, which must be a volume: each channel's.
    pub fn cvolume(&mut self) -> Result<Vec<u32>, TagError> {
        self.tag(CVOLUME, "a volume")?;
        self.cvolume_after_tag()
    }

    fn sample_spec_after_tag(&mut self) -> Result<SampleSpec, TagError> {
        let (format, channels) = (self.byte()?, self.byte()?);
        Ok(SampleSpec { format, channels, rate: u32::from_be_bytes(self.array()?) })
    }

    fn channel_map_after_tag(&mut self) -> Result<Vec<u8>, TagError> {
        let channels = self.channels()?;
        Ok(self.take(channels)?.to_vec())
    }

    fn cvolume_after_tag(&mut self) -> Result<Vec<u32>, TagError> {
        let channels = self.channels()?;
        (0..channels).map(|_| self.array().map(u32::from_be_bytes)).collect()
    }

    /// Takes the tag `tag`, which the reply has at this place.
    fn tag(&mut self, tag: u8, expected: &'static str) -> Result<(), TagError> {
        match self.byte()? {
            found if found == tag => Ok(()),
            found => Err(TagError::Unexpected { expected, found }),
        }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], TagError> {
        let (taken, rest) = self.rest.split_at_checked(count).ok_or(TagError::Truncated)?;
        self.rest = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, TagError> {
        self.array().map(|[byte]| byte)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], TagError> {
        let (taken, rest) = self.rest.split_first_chunk().ok_or(TagError::Truncated)?;
        self.rest = rest;
        Ok(*taken)
    }

    /// A string's bytes up to its NUL, which is taken too.
    fn text(&mut self) -> Result<String, TagError> {
        let end = self.rest.iter().position(|&byte| byte == 0).ok_or(TagError::Truncated)?;
        let text = self.take(end)?;
        self.take(1)?;
        String::from_utf8(text.to_vec()).map_err(|_| TagError::NotUtf8)
    }

    /// The bytes of an arbitrary value, after its tag: a length, then that many bytes.
    fn sized(&mut self) -> Result<&'a [u8], TagError> {
        let length = u32::from_be_bytes(self.array()?);
        self.take(usize::try_from(length).map_err(|_| TagError::Truncated)?)
    }

    /// A channel count, at most [`MAX_CHANNELS`].
    fn channels(&mut self) -> Result<usize, TagError> {
        let count = self.byte()?;
        let channels = usize::from(count);
        if channels > MAX_CHANNELS { Err(TagError::TooManyChannels(count)) } else { Ok(channels) }
    }

    /// A property list's entries after its tag, up to the null string that ends them. Each part
    /// is read by its own tag, so a list cannot hold another.
    fn proplist(&mut self) -> Result<Proplist, TagError> {
        let mut entries = Vec::new();
        loop {
            let key = match self.byte()? {
                NULL_STRING => return Ok(Proplist(entries)),
                STRING => self.text()?,
                found => return Err(TagError::Unexpected { expected: "a property key", found }),
            };
            if key.is_empty() || !key.is_ascii() {
                return Err(TagError::BadProperty);
            }
            let length = self.u32()?;
            self.tag(ARBITRARY, "a property value")?;
            let value = self.sized()?;
            if length > MAX_PROPERTY || usize::try_from(length) != Ok(value.len()) {
                return Err(TagError::BadProperty);
            }
            entries.push((key, value.to_vec()));
        }
    }
}

/// Writes values into a payload.
#[derive(Debug, Default)]
pub struct Writer(Vec<u8>);

impl Writer {
    /// An empty payload.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Adds `value`. A string stops at its first NUL, as `pa_tagstruct_puts` writes one, and a
    /// channel map or a volume at [`MAX_CHANNELS`], all a server reads; a value over 4 GiB
    /// cannot be framed ([`crate::packet::MAX_FRAME`]).
    pub fn put(&mut self, value: &Value) -> &mut Self {
        let bytes = &mut self.0;
        match value {
            Value::U8(byte) => bytes.extend([U8, *byte]),
            Value::U32(number) => tagged(bytes, U32, &number.to_be_bytes()),
            Value::U64(number) => tagged(bytes, U64, &number.to_be_bytes()),
            Value::S64(number) => tagged(bytes, S64, &number.to_be_bytes()),
            Value::Usec(number) => tagged(bytes, USEC, &number.to_be_bytes()),
            Value::Bool(true) => bytes.push(TRUE),
            Value::Bool(false) => bytes.push(FALSE),
            Value::String(text) => put_string(bytes, text.as_deref()),
            Value::Arbitrary(value) => put_sized(bytes, value),
            Value::SampleSpec(spec) => {
                bytes.extend([SAMPLE_SPEC, spec.format, spec.channels]);
                bytes.extend(spec.rate.to_be_bytes());
            }
            Value::ChannelMap(map) => {
                let map = map.get(..MAX_CHANNELS).unwrap_or(map);
                bytes.extend([CHANNEL_MAP, u8::try_from(map.len()).unwrap_or(u8::MAX)]);
                bytes.extend(map);
            }
            Value::Cvolume(volumes) => {
                let volumes = volumes.get(..MAX_CHANNELS).unwrap_or(volumes);
                bytes.extend([CVOLUME, u8::try_from(volumes.len()).unwrap_or(u8::MAX)]);
                bytes.extend(volumes.iter().flat_map(|volume| volume.to_be_bytes()));
            }
            Value::Proplist(list) => {
                bytes.push(PROPLIST);
                for (key, value) in list.entries() {
                    put_string(bytes, Some(key));
                    tagged(bytes, U32, &length_of(value).to_be_bytes());
                    put_sized(bytes, value);
                }
                bytes.push(NULL_STRING);
            }
        }
        self
    }

    /// The payload.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

fn tagged(bytes: &mut Vec<u8>, tag: u8, value: &[u8]) {
    bytes.push(tag);
    bytes.extend(value);
}

fn put_string(bytes: &mut Vec<u8>, text: Option<&str>) {
    let Some(text) = text else { return bytes.push(NULL_STRING) };
    let text = text.split('\0').next().unwrap_or_default();
    bytes.push(STRING);
    bytes.extend(text.as_bytes());
    bytes.push(0);
}

fn put_sized(bytes: &mut Vec<u8>, value: &[u8]) {
    tagged(bytes, ARBITRARY, &length_of(value).to_be_bytes());
    bytes.extend(value);
}

fn length_of(value: &[u8]) -> u32 {
    u32::try_from(value.len()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
