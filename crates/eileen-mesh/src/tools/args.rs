//! The arguments of a call, read into what its tool takes.

use eileen_contracts::ids::AgentId;
use serde::de::value::Error;
use serde::de::{DeserializeOwned, Deserializer, Error as _, Visitor};
use serde::{Deserialize as _, forward_to_deserialize_any};
use serde_json::Value;

use super::trouble::Trouble;

/// Reads them. One that the tool does not take is refused: whoever gives `dir` for `folder` would
/// otherwise get an agent in an empty folder, and never hear why.
pub(super) fn read<A: DeserializeOwned>(args: &Value) -> Result<A, Trouble> {
    let takes = names::<A>();
    let given = args.as_object().into_iter().flat_map(|given| given.keys());
    let given: Vec<_> = given.filter(|name| !takes.contains(&name.as_str())).cloned().collect();
    if !given.is_empty() {
        return Err(Trouble::Unknown { given, takes });
    }
    A::deserialize(args).map_err(|error| {
        let several = args.get("agents").and_then(Value::as_array);
        let mut agents = args.get("agent").into_iter().chain(several.into_iter().flatten());
        agents.find(|agent| AgentId::deserialize(*agent).is_err()).map_or_else(
            || Trouble::Arguments(error.to_string()),
            |agent| {
                let agent = agent.as_str().map_or_else(|| agent.to_string(), str::to_owned);
                Trouble::NotAnAgent(agent)
            },
        )
    })
}

/// Refuses words that would give an agent nothing to do.
pub(super) fn some(what: &'static str, words: &str) -> Result<(), Trouble> {
    if words.trim().is_empty() { Err(Trouble::Empty(what)) } else { Ok(()) }
}

/// The names of what `A` holds, as its reader knows them: whoever reads a struct first says which
/// fields it looks for.
fn names<A: DeserializeOwned>() -> &'static [&'static str] {
    let mut names = Names(&[]);
    drop(A::deserialize(&mut names));
    names.0
}

/// Holds nothing to read, and remembers which fields were looked for.
struct Names(&'static [&'static str]);

impl<'de> Deserializer<'de> for &mut Names {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error::custom("there is nothing to read"))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.0 = fields;
        self.deserialize_any(visitor)
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option
        unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}
