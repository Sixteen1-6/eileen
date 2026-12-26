//! Whether a call reaches Eileen's own files: a path that was looked up, a word of a line, or a
//! text that a tool is given.

use serde_json::Value;

use super::places::{fits, split};
use super::rough::Word;
use super::{Look, MAX_PATH, Reading};

impl Look<'_> {
    /// Whether `path` is a file of Eileen's that is closed, or that the call `changes` though
    /// nobody may.
    pub(super) fn is_own(&self, path: &[String], changes: bool) -> bool {
        let is = |own: &Vec<String>| reaches(path, own, false);
        (self.data.iter().any(is) && !self.is_work(path))
            || (changes && self.program.iter().any(is))
    }

    /// Whether `path` is in a folder that a session or a job works in.
    pub(super) fn is_work(&self, path: &[String]) -> bool {
        self.work.iter().any(|work| !work.is_empty() && path.starts_with(work))
    }

    /// Whether `word` names a file of Eileen's, by itself or behind an option. Its program files
    /// may be run, but nobody can tell what else is done with one that a line names.
    pub(super) fn names_own(&mut self, word: &Word, is_given: bool) -> bool {
        self.readings(&word.pieces).iter().any(|Reading { text, .. }| {
            let pieces = text.split(['=', ':', ',']).chain([text.as_str()]);
            pieces.filter(|text| !text.is_empty()).any(|text| {
                let small = text.to_lowercase();
                // Only what has such a name in it, or starts where one is, needs to be looked up.
                if !self.near
                    && !text.starts_with('~')
                    && !split(&small).any(|part| self.is_own_name(part))
                {
                    return false;
                }
                let places = self.places(&Reading { text: text.to_owned(), emptied: false });
                places.iter().any(|place| self.is_own(&place.path, is_given))
            })
        })
    }

    /// Whether a text in `values` is as a whole the path of a file of Eileen's that is closed, or that
    /// the call `changes` though nobody may, or whether there is too much to say. A text that only
    /// speaks of such a path reaches nothing.
    fn named_in(&mut self, mut values: Vec<&Value>, changes: bool) -> bool {
        while let Some(value) = values.pop() {
            match value {
                Value::String(text) => {
                    let text = text.trim();
                    let text = text.strip_prefix("file://").unwrap_or(text);
                    let reading = Reading { text: text.to_owned(), emptied: false };
                    if text.len() <= MAX_PATH
                        && self.places(&reading).iter().any(|at| self.is_own(&at.path, changes))
                    {
                        return true;
                    }
                }
                Value::Array(more) => values.extend(more),
                Value::Object(fields) => values.extend(fields.values()),
                Value::Null | Value::Bool(_) | Value::Number(_) => {}
            }
        }
        self.cut
    }

    /// Whether `part` may be the last name of the path to a file of Eileen's. No path without it
    /// leads to one.
    pub(super) fn is_own_name(&self, part: &str) -> bool {
        self.data
            .iter()
            .chain(&self.program)
            .filter_map(|own| own.last())
            .any(|own| fits(part, own))
    }

    /// Whether `tool` names a file of Eileen's in its `input`, whatever the runtime looked up. It
    /// knows the paths of some tools only, and in the bypass mode the others run too.
    pub(super) fn tool_names_own(&mut self, tool: &str, input: &Value) -> bool {
        // What else these hold is a pattern, or what a file is to say.
        let fields: &[&str] = match tool {
            "Read" | "Edit" | "Write" => &["file_path"],
            "Grep" => &["path", "glob"],
            "Glob" => &["path", "pattern"],
            _ => &[],
        };
        let texts = if fields.is_empty() {
            vec![input]
        } else {
            fields.iter().filter_map(|field| input.get(field)).collect()
        };
        self.named_in(texts, !matches!(tool, "Read" | "Grep" | "Glob"))
    }
}

/// Whether `path` is `own` or lies in it, or with `whole` whether it holds it.
pub(super) fn reaches(path: &[String], own: &[String], whole: bool) -> bool {
    !own.is_empty()
        && (whole || own.len() <= path.len())
        && path.iter().zip(own).all(|(part, name)| fits(part, name))
}
