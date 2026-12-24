//! The methods about one clip: its colour versions, its Fusion compositions and its grade.
//!
//! Each names the clip by its [`super::timeline::Item::id`], since the playhead may stand on
//! another clip by the time the request runs, and surely does when an edit is undone much later.
//!
//! An edit gives back what was there before it as well. A name that was there already proves
//! nothing, and taking the edit back would then take back something else.

use serde::de::Error;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::{BadArgument, Current, Method, Names, list};

/// The start of the name of all that Eileen adds to a clip on its own.
pub const OWN_PREFIX: &str = "eileen-";

/// An empty result: Resolve said yes, and has no way to show what came of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nothing;

impl<'de> Deserialize<'de> for Nothing {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Lua writes an empty table in either way. A `false` in its place would be Resolve's no.
        let result = Value::deserialize(deserializer)?;
        let empty = result == json!({}) || result == json!([]);
        if empty { Ok(Self) } else { Err(D::Error::custom("it is not empty")) }
    }
}

/// Lists a clip's local colour versions. When the current one is remote, the result names none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Versions {
    /// The clip.
    pub item: String,
}

impl Method for Versions {
    const NAME: &'static str = "versions";
    type Reply = Names;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.item.clone()])
    }
}

/// Loads one of a clip's local colour versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadVersion {
    /// The clip.
    pub item: String,
    /// The version's name.
    pub name: String,
}

impl Method for LoadVersion {
    const NAME: &'static str = "load_version";
    type Reply = Current;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.item.clone(), self.name.clone()])
    }

    fn is_so(&self, reply: &Current) -> bool {
        reply.current == self.name
    }
}

/// Adds a local colour version to a clip and makes it current.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddVersion {
    /// The clip.
    pub item: String,
    /// The version's name, which none of the clip's has.
    pub name: String,
}

/// What `add_version` gives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Added {
    /// The local versions that the clip had before.
    #[serde(deserialize_with = "list")]
    pub before: Vec<String>,
    /// The one of them that was current, which undoes the grade on the new one.
    pub previous: String,
    /// The version that is current now.
    pub current: String,
}

impl Method for AddVersion {
    const NAME: &'static str = "add_version";
    type Reply = Added;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.item.clone(), self.name.clone()])
    }

    /// Without a version to go back to, nothing would undo what comes next.
    fn is_so(&self, reply: &Added) -> bool {
        let new = reply.current == self.name && !reply.before.contains(&self.name);
        new && reply.before.contains(&reply.previous)
    }
}

/// Lists a clip's Fusion compositions. Resolve cannot say which one is current, so the result
/// names it only when there is just one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FusionComps {
    /// The clip.
    pub item: String,
}

impl Method for FusionComps {
    const NAME: &'static str = "fusion_comps";
    type Reply = Names;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.item.clone()])
    }
}

/// Imports a generated composition onto a clip, which Resolve then uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFusionComp {
    /// The clip.
    pub item: String,
    /// The `.setting` or `.comp` file.
    pub file: String,
    /// The name it gets, `eileen-...`, which none of the clip's has.
    pub name: String,
}

/// What `import_fusion_comp` gives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Imported {
    /// The compositions that the clip had before.
    #[serde(deserialize_with = "list")]
    pub before: Vec<String>,
    /// Those that it has now.
    #[serde(deserialize_with = "list")]
    pub names: Vec<String>,
}

impl Method for ImportFusionComp {
    const NAME: &'static str = "import_fusion_comp";
    type Reply = Imported;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.item.clone(), self.file.clone(), own(&self.name)?])
    }

    fn is_so(&self, reply: &Imported) -> bool {
        reply.names.contains(&self.name) && !reply.before.contains(&self.name)
    }
}

/// Loads one of a clip's compositions. Resolve cannot say which one is current, so its yes is all
/// there is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadFusionComp {
    /// The clip.
    pub item: String,
    /// The composition's name.
    pub name: String,
}

impl Method for LoadFusionComp {
    const NAME: &'static str = "load_fusion_comp";
    type Reply = Nothing;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.item.clone(), self.name.clone()])
    }
}

/// Deletes a composition that Eileen imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteFusionComp {
    /// The clip.
    pub item: String,
    /// The composition's name, `eileen-...`.
    pub name: String,
}

impl Method for DeleteFusionComp {
    const NAME: &'static str = "delete_fusion_comp";
    /// The compositions that the clip has left.
    type Reply = Names;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![self.item.clone(), own(&self.name)?])
    }

    fn is_so(&self, reply: &Names) -> bool {
        !reply.names.contains(&self.name)
    }
}

/// Puts a generated grade on a clip, in place of all that its current colour version has. So it
/// goes only to a version that was added for it, and never to one of the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyDrx {
    /// The clip.
    pub item: String,
    /// The version, `eileen-...`, which has to be the current one.
    pub version: String,
    /// The `.drx` file. The label of its node is the version's name.
    pub file: String,
    /// Whether it goes to every node layer, from Resolve 21.1.1 on.
    pub all_layers: bool,
}

/// What `apply_drx` gives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Graded {
    /// The labels that the nodes of the clip had before.
    #[serde(deserialize_with = "list")]
    pub before: Vec<String>,
    /// Those that they have now.
    #[serde(deserialize_with = "list")]
    pub labels: Vec<String>,
    /// The version that is current now.
    pub current: String,
}

impl Method for ApplyDrx {
    const NAME: &'static str = "apply_drx";
    type Reply = Graded;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        let all_layers = self.all_layers.to_string();
        Ok(vec![self.item.clone(), own(&self.version)?, self.file.clone(), all_layers])
    }

    /// Resolve can say yes and put the grade on the clip's colour group instead, where going back
    /// to another version does not undo it.
    fn is_so(&self, reply: &Graded) -> bool {
        let new = reply.labels.contains(&self.version) && !reply.before.contains(&self.version);
        new && reply.current == self.version
    }
}

/// The name of something that is Eileen's own.
fn own(name: &str) -> Result<String, BadArgument> {
    match name.strip_prefix(OWN_PREFIX) {
        Some(rest) if !rest.is_empty() => Ok(name.to_owned()),
        _ => Err(BadArgument::NotOwn),
    }
}

#[cfg(test)]
mod tests;
