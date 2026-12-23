//! [`Route`], the open name of whatever does a piece of work.
//!
//! A name is text that follows a rule, not one of a list, so a job, a setting or another
//! computer may name a route this build has never heard of and still be read whole. Which
//! routes can run is not decided here: `eileen-harness` answers `RouteUnavailable` for a route
//! it has no driver for. The rule is the public ACP registry's own for an agent's id
//! (`agent.schema.json`, `^[a-z][a-z0-9-]*$`), with a length limit that keeps the type `Copy`.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::ParseError;

/// The most characters in a route's name.
const MOST: usize = 31;
/// The rule a name follows, as an error states it.
const RULE: &str = "a lower-case letter, then up to 30 lower-case letters, digits and hyphens";

/// A route: which vendor harness or model family does a piece of work. Workers are named only
/// by route. Any name that follows the rule is a route, known to this build or not.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Route {
    /// The name's ASCII bytes, then zeros. Two routes are equal exactly when their names are,
    /// and they sort as their names do.
    name: [u8; MOST],
    /// How many bytes the name takes.
    len: u8,
}

impl Route {
    /// Claude, through the user's own signed-in `claude` CLI. The only route built in v0.1.
    pub const CLAUDE: Self = Self::known("claude");
    /// The Codex app server (a designed slot).
    pub const CODEX: Self = Self::known("codex");
    /// Grok over ACP (a designed slot).
    pub const GROK: Self = Self::known("grok");
    /// `DeepSeek` (a designed slot; its API key is the one key Eileen would store).
    pub const DEEPSEEK: Self = Self::known("deepseek");
    /// A local model (a designed slot).
    pub const LOCAL: Self = Self::known("local");

    /// The routes this build has a proper name for. Not every route there is: a name outside
    /// this list is still a route.
    pub const KNOWN: [Self; 5] =
        [Self::CLAUDE, Self::CODEX, Self::GROK, Self::DEEPSEEK, Self::LOCAL];

    /// One of this build's own names, copied at compile time; a unit test holds each to the
    /// rule.
    const fn known(text: &str) -> Self {
        let (name, len) = copied(text.as_bytes());
        Self { name, len }
    }

    /// Validates and wraps a name.
    pub fn new(text: &str) -> Result<Self, ParseError> {
        let bytes = text.as_bytes();
        let valid = bytes.len() <= MOST
            && bytes.first().is_some_and(u8::is_ascii_lowercase)
            && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');
        if !valid {
            return Err(ParseError::Invalid { what: "Route", rule: RULE });
        }
        let (name, len) = copied(bytes);
        Ok(Self { name, len })
    }

    /// The name, as it is stored and sent.
    #[must_use]
    pub fn as_str(&self) -> &str {
        let name = self.name.get(..usize::from(self.len)).unwrap_or_default();
        std::str::from_utf8(name).unwrap_or_default()
    }

    /// The only place a worker's user-facing name is defined. A route this build has no proper
    /// name for is called by its own.
    #[must_use]
    pub fn display_name(&self) -> &str {
        match *self {
            Self::CLAUDE => "Claude",
            Self::CODEX => "Codex",
            Self::GROK => "Grok",
            Self::DEEPSEEK => "DeepSeek",
            Self::LOCAL => "Local model",
            _ => self.as_str(),
        }
    }

    /// Whether v0.1 builds this route: true only for Claude.
    #[must_use]
    pub const fn built_in_v0_1(self) -> bool {
        matches!(self, Self::CLAUDE)
    }
}

/// The first [`MOST`] bytes of `bytes`, then zeros, and how many were copied.
const fn copied(bytes: &[u8]) -> ([u8; MOST], u8) {
    let mut name = [0; MOST];
    let mut rest = bytes;
    let mut room: &mut [u8] = &mut name;
    let mut len = 0;
    while let ([byte, later @ ..], [slot, free @ ..]) = (rest, room) {
        *slot = *byte;
        rest = later;
        room = free;
        len += 1;
    }
    (name, len)
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Route({})", self.as_str())
    }
}

impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Route {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

impl Serialize for Route {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Route {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Cow::<'de, str>::deserialize(deserializer)?;
        Self::new(&text).map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Route {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("Route")
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^[a-z][a-z0-9-]{0,30}$",
            "description": "Which vendor harness or model family does the work, by an open name: \
                claude, codex, grok, deepseek, local or another. v0.1 runs claude only.",
            "examples": Self::KNOWN,
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use schemars::SchemaGenerator;

    use super::{JsonSchema, MOST, RULE, Route};

    #[test]
    fn route_names_are_defined_once_and_only_claude_is_built() {
        let names: Vec<_> = Route::KNOWN.iter().map(Route::display_name).collect();
        assert_eq!(names, ["Claude", "Codex", "Grok", "DeepSeek", "Local model"], "names");
        let built: Vec<_> = Route::KNOWN.into_iter().filter(|r| r.built_in_v0_1()).collect();
        assert_eq!(built, [Route::CLAUDE], "built in v0.1");
        let wire: Vec<_> = Route::KNOWN.iter().map(|r| serde_json::to_string(r).unwrap()).collect();
        assert_eq!(
            wire,
            ["\"claude\"", "\"codex\"", "\"grok\"", "\"deepseek\"", "\"local\""],
            "the names saved jobs and settings already hold"
        );
        for route in Route::KNOWN {
            assert_eq!(Route::new(route.as_str()).unwrap(), route, "keeps the rule");
        }
    }

    #[test]
    fn a_route_this_build_does_not_know_is_read_and_written_back_whole() {
        // Two from the public ACP registry, one that only looks like Claude, one letter, and
        // the longest there can be.
        let longest = "z".repeat(MOST);
        for name in ["github-copilot-cli", "opencode-v2", "claude-acp", "x", longest.as_str()] {
            let text = format!("\"{name}\"");
            let route: Route = serde_json::from_str(&text).unwrap();
            assert_eq!(serde_json::to_string(&route).unwrap(), text, "round trip");
            assert_eq!(route.display_name(), name, "called by its own name");
            assert!(!route.built_in_v0_1(), "nothing here runs it");
            assert!(!Route::KNOWN.contains(&route), "and it is none of the known ones");
        }
    }

    #[test]
    fn a_name_outside_the_rule_is_refused() {
        let long = "z".repeat(MOST + 1);
        for name in
            ["", "Claude", "9router", "-codex", "co dex", "codex\n", "a_b", "a.b", "é", &long]
        {
            assert!(Route::new(name).is_err(), "{name:?} is refused");
            let text = serde_json::to_string(name).unwrap();
            assert!(serde_json::from_str::<Route>(&text).is_err(), "{name:?} from JSON too");
        }
    }

    #[test]
    fn the_schema_and_the_error_state_the_length_that_is_read() {
        let later = MOST - 1;
        let schema = Route::json_schema(&mut SchemaGenerator::default());
        let pattern = schema.get("pattern").and_then(|p| p.as_str()).unwrap();
        assert_eq!(pattern, format!("^[a-z][a-z0-9-]{{0,{later}}}$"), "the schema's");
        assert!(RULE.contains(&format!("up to {later} ")), "the error's: {RULE}");
    }

    proptest! {
        #[test]
        fn names_that_keep_the_rule_round_trip_and_sort_as_text(
            a in "[a-z][a-z0-9-]{0,30}",
            b in "[a-z][a-z0-9-]{0,30}",
        ) {
            let (left, right) = (Route::new(&a).unwrap(), Route::new(&b).unwrap());
            prop_assert_eq!(left.as_str(), &a);
            prop_assert_eq!(left.cmp(&right), a.cmp(&b));
            prop_assert_eq!(left == right, a == b);
        }
    }
}
