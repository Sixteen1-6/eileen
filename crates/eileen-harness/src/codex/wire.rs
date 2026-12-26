//! The messages between Eileen and `codex app-server` (BUILD.md section 3.3.8, decision D110).
//!
//! Each is one line of JSON, as in JSON-RPC but without its `jsonrpc` field:
//!
//! - a request, `{"id":1,"method":"turn/start","params":{..}}`, which either side can make;
//! - its answer, `{"id":1,"result":{..}}` or `{"id":1,"error":{"code":-32600,"message":".."}}`;
//! - an event, `{"method":"turn/completed","params":{..}}`, which gets no answer.
//!
//! Codex knows about 300 of them. The few that the driver uses are here, each with only the
//! fields that it uses: [`requests`] has what Eileen asks and what it reads of the answers,
//! [`events`] what Codex tells, and [`questions`] what Codex asks and what Eileen can say to it.
//!
//! What Codex writes is untrusted, and much of it is private: the answer to `account/read` has
//! the person's e-mail address in it, and the one to `config/read` the keys in their settings.
//! So [`parse`] reads what names a line and then the fields that the driver uses, and keeps
//! nothing else, not even in an error. What a person, a model or a program wrote is [`Raw`]: it
//! is not redacted yet, and `{:?}` does not show it.
//!
//! A newer Codex may say more. A field, a word or a message that this version of Eileen does not
//! know costs nothing else. One that it knows and cannot read is never taken for unknown: an
//! answer fails its request, and an event or a question stands there without its content, so that
//! the driver decides what that means. The same goes for a line over [`MAX_LINE_BYTES`], which is
//! named and not read. The exception is a [`Form`], whose other form can be either.
//!
//! What the driver looks into is held as `serde_json` holds it for a moment, which can take some
//! 70 times the length of a line made for that. So is the whole of an item, of a hook and of a
//! server's question, since the word that says what it is can stand at its end. The rest of a line
//! takes nothing. An item nested more than some 120 deep cannot be read.

use eileen_contracts::ids::{Personal, Untrusted};
use std::marker::PhantomData;

use serde::de::value::MapAccessDeserializer;
use serde::de::{DeserializeOwned, Error as _, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

pub use crate::stream::MAX_LINE_BYTES;
use crate::stream::{MAX_KIND_BYTES, cut};
use events::Event;
use questions::Question;
use requests::Request;

/// Makes the enum of what Codex tells or asks from one table: each kind with its method and what
/// the driver reads of it.
macro_rules! kinds {
    (
        $(#[$doc:meta])+
        $name:ident {
            $($(#[$kind_doc:meta])+ $kind:ident($method:literal) -> $content:ty;)+
        }
    ) => {
        $(#[$doc])+
        ///
        /// Each has its content, or none if the line was too long or has another form than this
        /// version of Eileen knows.
        #[derive(Debug, Clone, PartialEq)]
        pub enum $name {
            $($(#[$kind_doc])+ $kind(Option<$content>),)+
            /// One that this version of Eileen does not know, with at most the first 64 bytes of
            /// its name.
            Unknown(String),
        }

        impl $name {
            /// Whether `method` names one.
            pub(crate) fn knows(method: &str) -> bool {
                matches!(method, $($method)|+)
            }

            /// The one that `method` names, with its content from `line`.
            pub(super) fn read(method: String, line: Option<&[u8]>) -> Self {
                match method.as_str() {
                    $($method => Self::$kind(line.and_then(super::content)),)+
                    _ => Self::Unknown(method),
                }
            }
        }
    };
}

pub mod events;
pub mod questions;
pub mod requests;
#[cfg(test)]
mod tests;

/// Something as Codex wrote it: untrusted, not redacted, and hidden from `{:?}`.
pub type Raw<T> = Untrusted<Personal<T>>;

/// Something that the driver does not look into. Behind an `Option` it still says that something
/// is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(from = "IgnoredAny")]
pub struct Anything;

impl From<IgnoredAny> for Anything {
    fn from(_: IgnoredAny) -> Self {
        Self
    }
}

/// Something that Codex writes in more than one form: as a word, say, and as an object when it has
/// more to tell. The other form can also be the one that the driver reads with a part of it wrong,
/// so whoever needs the known one goes by that alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Form<T> {
    /// The form that the driver reads.
    Known(T),
    /// Another.
    Other(Anything),
}

/// Something that is an object. The types here would take a list as well, value by value.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(AnObject(PhantomData)).map(Self)
    }
}

/// Reads what an [`Object`] holds.
struct AnObject<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for AnObject<T> {
    type Value = T;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map))
    }
}

/// The longest id that is a text. Codex gives numbers, and an id is kept until its answer is there.
pub(crate) const MAX_ID_BYTES: usize = 256;

/// The id of a request, which its answer repeats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Id {
    /// A number, as Eileen and Codex both give.
    Number(i64),
    /// A text, which the protocol allows too.
    Text(String),
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(AnId)
    }
}

/// Reads an [`Id`]. An untagged enum would first hold whatever stands there, however large.
struct AnId;

impl Visitor<'_> for AnId {
    type Value = Id;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a whole number or a text")
    }

    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Id, E> {
        Ok(Id::Number(v))
    }

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Id, E> {
        i64::try_from(v).map(Id::Number).map_err(E::custom)
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Id, E> {
        if v.len() > MAX_ID_BYTES {
            return Err(E::custom("the id is too long"));
        }
        Ok(Id::Text(v.to_owned()))
    }
}

/// One line of Codex's.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// The answer to the request of this id. [`answer`] reads it, since only the driver knows
    /// what it had asked.
    Answer(Id),
    /// Something that Codex tells.
    Event(Event),
    /// Something that Codex asks under this id. It waits until [`Question::reply`] is written.
    Question(Id, Question),
    /// None of these.
    Malformed {
        /// The line's length in bytes, saturating.
        line_len: u32,
        /// What was wrong, for the log.
        reason: &'static str,
    },
}

/// Why a request has no answer that can be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoAnswer {
    /// Codex refused the request, or could not do it.
    #[error("Codex refused the request with the code {code}")]
    Refused {
        /// JSON-RPC's code, such as -32600 for a request that does not fit.
        code: i64,
        /// Why, in Codex's words. They can quote the person's settings.
        message: Raw<String>,
    },
    /// The answer is longer than [`MAX_LINE_BYTES`].
    #[error("Codex's answer is too long to be read")]
    TooLong,
    /// The answer lacks something that the driver uses, or has it in another form.
    #[error("Codex's answer has another form than this version of Eileen knows")]
    Unreadable,
}

/// The error in an answer. Its words are Codex's ([`Raw`]) or Eileen's.
#[derive(Serialize, Deserialize)]
struct Refusal<Words> {
    code: i64,
    message: Words,
}

/// What names a line.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Head {
    pub(crate) id: Option<Id>,
    /// At most [`MAX_KIND_BYTES`] of it, which is more than any name that [`parse`] knows has.
    pub(crate) method: Option<String>,
    /// Whether there is a `result`.
    pub(crate) result: bool,
    /// Whether there is an `error`.
    pub(crate) error: bool,
}

/// The names that [`Head`] looks for.
#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "lowercase")]
enum Name {
    Id,
    Method,
    Result,
    Error,
    #[serde(other)]
    Other,
}

impl Head {
    /// Reads what names `line`, and whether the line is one JSON object and nothing more. Of a
    /// line that was cut, that is what stands before the cut: Codex writes the names first.
    pub(crate) fn read(line: &[u8]) -> (Self, bool) {
        let mut head = Self::default();
        let mut json = serde_json::Deserializer::from_slice(line);
        let whole = json.deserialize_map(&mut head).and_then(|()| json.end()).is_ok();
        (head, whole)
    }
}

impl<'de> Visitor<'de> for &mut Head {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a message of Codex's")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut id = None;
        loop {
            let name = map.next_key()?;
            // A cut can go through the digits of an id, so an id counts once something follows it.
            if id.is_some() {
                self.id = id.take();
            }
            let twice = match name {
                None => return Ok(()),
                Some(Name::Id) => {
                    id = Some(map.next_value()?);
                    self.id.is_some()
                }
                Some(Name::Method) => {
                    let method: String = map.next_value()?;
                    let twice = self.method.is_some();
                    self.method.get_or_insert_with(|| cut(&method, MAX_KIND_BYTES).to_owned());
                    twice
                }
                Some(Name::Result) => {
                    let twice = std::mem::replace(&mut self.result, true);
                    map.next_value::<IgnoredAny>()?;
                    twice
                }
                Some(Name::Error) => {
                    let twice = std::mem::replace(&mut self.error, true);
                    map.next_value::<IgnoredAny>()?;
                    twice
                }
                Some(Name::Other) => {
                    map.next_value::<IgnoredAny>()?;
                    false
                }
            };
            if twice {
                return Err(A::Error::custom("a name stands twice"));
            }
        }
    }
}

/// Reads one line, without its line ending. Of a line over [`MAX_LINE_BYTES`], one byte more than
/// that is enough.
#[must_use]
pub fn parse(line: &[u8]) -> Line {
    let malformed = |reason| Line::Malformed {
        line_len: u32::try_from(line.len()).unwrap_or(u32::MAX),
        reason,
    };
    let readable = (line.len() <= MAX_LINE_BYTES).then_some(line);
    let (head, whole) = Head::read(line);
    if readable.is_some() && !whole {
        return malformed("the line is not one JSON object");
    }
    match head {
        // Neither of them is unknown, and what it says cannot be what its name says.
        Head { id: Some(_), method: Some(method), .. } if Event::knows(&method) => {
            malformed("the line asks what is an event")
        }
        Head { id: None, method: Some(method), .. } if Question::knows(&method) => {
            malformed("the line tells what is a question")
        }
        Head { id: Some(id), method: Some(method), result: false, error: false } => {
            Line::Question(id, Question::read(method, readable))
        }
        Head { id: None, method: Some(method), result: false, error: false } => {
            Line::Event(Event::read(method, readable))
        }
        Head { id: Some(id), method: None, result, error } if result != error => Line::Answer(id),
        Head { .. } => malformed("the line is no request, answer or event"),
    }
}

/// What an event or a question says, if it has the form that the driver knows.
fn content<Content: DeserializeOwned>(line: &[u8]) -> Option<Content> {
    #[derive(Deserialize)]
    struct Message<Content> {
        #[serde(bound(deserialize = "Content: Deserialize<'de>"))]
        params: Object<Content>,
    }
    serde_json::from_slice::<Message<Content>>(line).ok().map(|message| message.params.0)
}

/// Reads the answer to a request of the kind `R` from its line.
pub fn answer<R: Request>(line: &[u8]) -> Result<R::Answer, NoAnswer> {
    #[derive(Deserialize)]
    struct Message<Answer> {
        result: Option<Answer>,
        error: Option<Refusal<Raw<String>>>,
    }
    if line.len() > MAX_LINE_BYTES {
        return Err(NoAnswer::TooLong);
    }
    match serde_json::from_slice(line) {
        Ok(Message { error: Some(Refusal { code, message }), .. }) => {
            Err(NoAnswer::Refused { code, message })
        }
        Ok(Message { result: Some(answer), error: None }) => Ok(answer),
        Ok(Message { result: None, error: None }) | Err(_) => Err(NoAnswer::Unreadable),
    }
}

/// A message of Eileen's.
#[derive(Serialize)]
#[serde(untagged)]
enum Out<'a, T> {
    Request { id: i64, method: &'static str, params: &'a T },
    Event { method: &'static str },
    Answer { id: &'a Id, result: T },
    Refusal { id: &'a Id, error: Refusal<&'static str> },
}

impl<T: Serialize> Out<'_, T> {
    /// The message as its line, with the line feed. Writing it cannot fail: every type that goes
    /// into one has texts as its keys.
    fn line(&self) -> String {
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }
}

/// The line that sends `request` under the number `id`.
#[must_use]
pub fn request<R: Request>(id: i64, request: &R) -> String {
    Out::Request { id, method: R::METHOD, params: request }.line()
}

/// The line that says that the answer to [`requests::Initialize`] has come. Codex takes nothing
/// else before it.
#[must_use]
pub fn initialized() -> String {
    Out::<()>::Event { method: "initialized" }.line()
}
