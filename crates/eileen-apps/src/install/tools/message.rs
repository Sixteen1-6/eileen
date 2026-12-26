//! Reading a line that a server wrote.
//!
//! Only what counts is kept, by where it stands in a message, and the rest is passed over. So it
//! takes no memory, whatever a stranger put there: a line of 8 MiB can hold more than a million
//! objects, each a hundred times as large in memory. And it cannot spoil the line. A server written
//! in JavaScript that cuts a description short can leave one half of an emoji, which JSON can say
//! and Rust's texts cannot.

use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::MAX_NAMES;

/// What counts of a value.
#[derive(Debug, Clone, Copy)]
enum Part {
    /// A text, a number or the like. An object or a list in its place counts as an empty one.
    Word,
    /// These fields of an object.
    Fields(&'static [(&'static str, Self)]),
    /// The first `MAX_NAMES` items of a list, each in the same way.
    Items(&'static Self),
}

use Part::{Fields, Items, Word};

/// A request, or the answer to one of the three that Eileen makes.
const MESSAGE: Part =
    Fields(&[("jsonrpc", Word), ("id", Word), ("method", Word), ("result", Fields(RESULT))]);
const RESULT: &[(&str, Part)] = &[
    // Of `server/discover` and `initialize`.
    ("supportedVersions", Items(&Word)),
    ("protocolVersion", Word),
    ("serverInfo", Fields(&[("name", Word), ("version", Word)])),
    ("capabilities", Fields(&[("tools", Fields(&[]))])),
    // Of `tools/list`.
    ("tools", Items(&Fields(&[("name", Word), ("inputSchema", Fields(&[("type", Word)]))]))),
    ("nextCursor", Word),
];
/// What an object has a field by this name for: that others were passed over.
const OTHERS: &str = "";

/// The message on this line, if it is one: an object with what [`MESSAGE`] names of it.
pub(super) fn read(line: &[u8]) -> Option<Map<String, Value>> {
    // As the SDKs do, so that a byte that is no text spoils only the word that it is in.
    let line = String::from_utf8_lossy(line);
    // Whether it is JSON is seen first: a name read as bytes may have anything in it.
    serde_json::from_str::<IgnoredAny>(&line).ok()?;
    let message = MESSAGE.deserialize(&mut serde_json::Deserializer::from_str(&line)).ok()?;
    if let Value::Object(message) = message { Some(message) } else { None }
}

impl<'de> DeserializeSeed<'de> for Part {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Part {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a value")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        if let Items(item) = self {
            while items.len() < MAX_NAMES
                && let Some(value) = seq.next_element_seed(*item)?
            {
                items.push(value);
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let known = if let Fields(known) = self { known } else { &[] };
        let mut fields = Map::new();
        while let Some(field) = map.next_key_seed(Known(known))? {
            if let Some((name, part)) = field {
                fields.insert((*name).to_owned(), map.next_value_seed(*part)?);
            } else {
                map.next_value::<IgnoredAny>()?;
                fields.insert(OTHERS.to_owned(), Value::Null);
            }
        }
        Ok(Value::Object(fields))
    }
}

/// Finds which of these the next field of an object is, if any. Its name is read as bytes, since
/// one with half of an emoji is no text either.
struct Known(&'static [(&'static str, Part)]);

impl<'de> DeserializeSeed<'de> for Known {
    type Value = Option<&'static (&'static str, Part)>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_bytes(self)
    }
}

impl Visitor<'_> for Known {
    type Value = Option<&'static (&'static str, Part)>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the name of a field")
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E> {
        Ok(self.0.iter().find(|(name, _)| name.as_bytes() == v))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{MAX_NAMES, read};

    fn message(line: &str) -> Value {
        read(line.as_bytes()).map_or(Value::Null, Value::Object)
    }

    #[test]
    fn a_message_keeps_what_counts_of_it() {
        let line = r#"{"jsonrpc":"2.0","id":-1,"result":{"tools":[{"name":"goto","title":"Go to",
            "inputSchema":{"type":"object","properties":{"type":{"name":"x"}}}},{"name":true},[1],7],
            "nextCursor":1.5,"capabilities":{"tools":{"listChanged":true},"prompts":{}},
            "protocolVersion":{"a":1},"supportedVersions":["a",null]}}"#;
        let kept = json!({ "jsonrpc": "2.0", "id": -1, "result": {
            "tools": [
                { "name": "goto", "": null, "inputSchema": { "type": "object", "": null } },
                { "name": true }, [], 7,
            ],
            "nextCursor": 1.5, "capabilities": { "tools": { "": null }, "": null },
            "protocolVersion": { "": null }, "supportedVersions": ["a", null],
        } });
        assert_eq!(message(&line.replace('\n', "")), kept);
        let other = r#"{"id":"a","method":"ping","params":{"id":1},"id":"b","error":null}"#;
        assert_eq!(message(other), json!({ "id": "b", "method": "ping", "": null }), "the last");
        for none in ["", "{", "[]", "null", "7", r#""{}""#, "{} {}", "{},", r#"{"id":1e999}"#] {
            assert_eq!(message(none), Value::Null, "{none}");
        }
    }

    #[test]
    fn what_is_passed_over_cannot_spoil_a_line() {
        let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
        for odd in [r#""\ud83d""#, r#"{"\ude00":0}"#, "1e999", &deep] {
            let tool = format!(r#"{{"name":"a","\ud83d":0,"x":{odd}}}"#);
            let line =
                format!(r#"{{"id":1,"method":[{odd}],"result":{{"\ude00":0,"tools":[{tool}]}}}}"#);
            let kept = json!({ "id": 1, "method": [], "result": {
                "": null, "tools": [{ "name": "a", "": null }],
            } });
            assert_eq!(message(&line), kept, "{odd:.20}");
        }
    }

    #[test]
    fn a_control_character_that_is_not_escaped_spoils_a_line() {
        for bad in ["\t", "\0", "\u{1b}[0m"] {
            for line in [format!("{{\"{bad}\":0}}"), format!("{{\"a\":[{{\"{bad}\\n\":0}}]}}")] {
                assert_eq!(message(&line), Value::Null, "{line:?}");
            }
        }
        assert_eq!(message(r#"{"\u001b\t":"\u0000"}"#), json!({ "": null }));
    }

    #[test]
    fn a_line_takes_no_more_memory_than_its_first_items() {
        let many = format!("[{}0]", r#"{"":0},"#.repeat(MAX_NAMES * 3));
        let kept = message(&format!(r#"{{"id":{many},"result":{{"tools":{many}}},"x":{many}}}"#));
        assert_eq!(kept["id"], json!([]));
        assert_eq!(kept["result"]["tools"].as_array().unwrap().len(), MAX_NAMES);
        assert_eq!(kept[""], Value::Null);
    }
}
