//! The methods of the Resolve bridge (BUILD.md section 2.7): what each takes, and what its
//! result holds. Here are those that find the project and the timeline a request is about;
//! [`timeline`], [`clip`] and [`render`] have the others.
//!
//! The bridge passes on what Resolve says, in Resolve's own words and units, and works nothing
//! out: that is done here, where it can be tested without Resolve. A method that changes
//! something gives back what Resolve shows afterwards, since Resolve says yes to things it did
//! not do, and [`Method::read`] checks that it is what was asked for. Where Resolve shows
//! nothing, as of the composition in use, the method says so.
//!
//! Every text in a result is the project's or Resolve's: untrusted (section 2.12).

use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::{Failure, MAX_ARG_CHARS, cut};
use crate::resolve::HELLO_NS;

const SECOND_NS: u64 = 1_000_000_000;

/// A method of the bridge, with its arguments.
pub trait Method {
    /// Its name in the request.
    const NAME: &'static str;
    /// How long Resolve has for it. These are first choices, until they are measured.
    const TIME_NS: u64 = 10 * SECOND_NS;
    /// What its result holds.
    type Reply: DeserializeOwned;

    /// Its arguments, in their order in the request.
    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(Vec::new())
    }

    /// Whether Resolve now shows what the request asked for.
    fn is_so(&self, _reply: &Self::Reply) -> bool {
        true
    }

    /// Reads the outcome of this request.
    fn read(&self, outcome: Result<Value, Failure>) -> Result<Self::Reply, Failure> {
        let reply = serde_json::from_value(outcome?)
            .map_err(|error| Failure::Unreadable(cut(&error.to_string())))?;
        if self.is_so(&reply) { Ok(reply) } else { Err(Failure::Unconfirmed) }
    }
}

/// Why an argument cannot be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadArgument {
    /// A name or a path is empty, over [`MAX_ARG_CHARS`], or holds a control character, which
    /// could end the argument or the request.
    #[error("a name or path for Resolve is empty, too long or holds a control character")]
    Text,
    /// It is not `HH:MM:SS:FF`, or `HH:MM:SS;FF` for drop frame.
    #[error("the timecode is not one that Resolve reads")]
    Timecode,
    /// A render's file name has to stay in the folder of its preset.
    #[error("the name of a rendered file holds a slash, a backslash or a colon, or only dots")]
    FileName,
    /// Eileen imports, deletes and grades only what is its own, named `eileen-...`.
    #[error("only what is named {}... is Eileen's own", clip::OWN_PREFIX)]
    NotOwn,
}

/// The name and the arguments of a request, as they stand on its line.
pub(super) fn line<M: Method>(request: &M) -> Result<String, BadArgument> {
    let mut line = M::NAME.to_owned();
    for arg in request.args()? {
        let too_long = arg.chars().count() > MAX_ARG_CHARS;
        if arg.is_empty() || too_long || arg.chars().any(char::is_control) {
            return Err(BadArgument::Text);
        }
        line.push('\t');
        line.push_str(&arg);
    }
    Ok(line)
}

/// Requests that take no argument and change nothing.
macro_rules! asks {
    ($($(#[$doc:meta])+ $request:ident($name:literal) -> $reply:ty;)+) => {$(
        $(#[$doc])+
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $request;

        impl Method for $request {
            const NAME: &'static str = $name;
            type Reply = $reply;
        }
    )+};
}

pub mod clip;
pub mod render;
pub mod timeline;

asks! {
    /// Lists the projects that can be opened. The open one is current, saved or not.
    ProjectsRecent("projects_recent") -> Names;
    /// Lists the open project's timelines.
    Timelines("timelines") -> Names;
}

/// Asks Resolve for its version, which shows that it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hello;

impl Method for Hello {
    const NAME: &'static str = "hello";
    const TIME_NS: u64 = HELLO_NS;
    type Reply = Version;
}

/// What `hello` gives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Version {
    /// `GetVersionString`.
    pub version: String,
}

/// Names that Resolve lists.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Names {
    /// All of them.
    #[serde(deserialize_with = "list")]
    pub names: Vec<String>,
    /// The current one, when there is one and Resolve can say which.
    pub current: Option<String>,
}

/// What is current after a request that changed it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Current {
    /// Its name.
    pub current: String,
}

/// Saves the open project and opens another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadProject {
    /// Its name, as [`ProjectsRecent`] gave it.
    pub name: String,
}

impl Method for LoadProject {
    const NAME: &'static str = "load_project";
    const TIME_NS: u64 = 60 * SECOND_NS;
    type Reply = Current;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.name.clone()])
    }

    fn is_so(&self, reply: &Current) -> bool {
        reply.current == self.name
    }
}

/// Makes a timeline current.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTimeline {
    /// Its name.
    pub name: String,
}

impl Method for SetTimeline {
    const NAME: &'static str = "set_timeline";
    type Reply = Current;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.name.clone()])
    }

    fn is_so(&self, reply: &Current) -> bool {
        reply.current == self.name
    }
}

/// A list. Lua cannot tell an empty one from an empty map, so `{}` is one too.
fn list<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let list = Value::deserialize(from)?;
    if list.as_object().is_some_and(Map::is_empty) {
        return Ok(Vec::new());
    }
    serde_json::from_value(list).map_err(D::Error::custom)
}

#[cfg(test)]
mod tests;
