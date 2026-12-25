//! A path followed by name, one component after the other, until no `.` and no `..` is left in it.
//! The folders and paths of a shell line are read this way (`super::shell`), and what the files of a
//! repository point at (`super::repository`).
//!
//! **A `..` has two readings.** A shell's `cd` and every program of Windows take it off the name
//! before it, so after `cd link` a `cd ..` is back where the first one started. The kernel goes to
//! the folder above the one that the link leads to, and with it `cat link/../x`, `git -C ..` and
//! whatever else a program opens, and `cd` too where the user has set zsh's `chase_links` or
//! `chase_dots` or bash's `physical`. A line does not say which of the two a word gets. So `..` is
//! followed only where both are the same folder: where the path so far leads, one folder up, is
//! where the path without its last name leads. Anywhere else the path is [`Unclear`]. As the two
//! agree after every name, it does not matter in which order a shell mixes them.

use eileen_platform::FinalPath;

use super::place::{Ask, Unclear, joined, read_two_ways, root_len, settle, share_of};
use super::{PathForm, separator};

/// A full path with no `.` or `..` in it.
#[derive(Debug, Clone)]
pub(super) struct Trail {
    /// What it starts from, with the separator after it: `/`, `C:\` or `\\host\share\`.
    root: String,
    /// The names below that.
    names: Vec<String>,
    /// How many of them a `..` may not take away, because another name of the same folder has
    /// others in their place.
    fixed: usize,
}

impl Trail {
    /// The trail of `path`, a full path as its OS writes it.
    pub(super) fn of(path: &str, ask: Ask<'_>) -> Result<Self, Unclear> {
        let (root, rest) = root_of(path, ask.at.form).ok_or(Unclear)?;
        let mut trail = Self { root, names: Vec::new(), fixed: 0 };
        trail.follow(rest, ask)?;
        Ok(trail)
    }

    /// Lets no `..` leave the folder it leads to now.
    pub(super) const fn fix(&mut self) {
        self.fixed = self.names.len();
    }

    /// Goes on from here by the names of `rest`, a path with no root.
    pub(super) fn follow(&mut self, rest: &str, ask: Ask<'_>) -> Result<(), Unclear> {
        let (separators, odd): (&[char], fn(char) -> bool) = match ask.at.form {
            PathForm::Windows => (&['\\', '/'], no_name_holds),
            PathForm::Linux => (&['/'], |_| false),
        };
        for name in rest.split(separators) {
            match name {
                "" | "." => {}
                ".." => self.up(ask)?,
                _ if name.contains(odd) => return Err(Unclear),
                _ => self.names.push(name.to_owned()),
            }
        }
        Ok(())
    }

    /// Goes to the folder above, where both readings of `..` agree on which one that is.
    fn up(&mut self, ask: Ask<'_>) -> Result<(), Unclear> {
        if self.names.is_empty() {
            // The folder above `/` is `/`. Above a drive Git Bash has a folder of its own.
            return if ask.at.form == PathForm::Linux { Ok(()) } else { Err(Unclear) };
        }
        if self.names.len() == self.fixed {
            return Err(Unclear);
        }
        let here = self.leads(ask)?;
        self.names.pop();
        let there = self.leads(ask)?;
        if above(&here, ask.at.form) == Some(there) { Ok(()) } else { Err(Unclear) }
    }

    /// Its final path as far as it exists.
    pub(super) fn found(&self, ask: Ask<'_>) -> Result<FinalPath, Unclear> {
        let path = self.path(ask.at.form);
        if read_two_ways(&path) {
            return Err(Unclear);
        }
        settle(path, ask).map(|(_, found)| found).map_err(|_| Unclear)
    }

    /// Its final path, the parts that do not exist as they are written.
    pub(super) fn leads(&self, ask: Ask<'_>) -> Result<String, Unclear> {
        self.found(ask).map(|found| joined(&found, ask.at.form))
    }

    /// The path itself, as its form writes it.
    pub(super) fn path(&self, form: PathForm) -> String {
        format!("{}{}", self.root, self.names.join(&separator(form).to_string()))
    }
}

/// The folder that holds `path`, a final path; `None` for a root.
pub(super) fn above(path: &str, form: PathForm) -> Option<String> {
    let (root, rest) = path.split_at_checked(root_len(path, form)?)?;
    let rest = rest.trim_end_matches(separator(form));
    match rest.rsplit_once(separator(form)) {
        Some((folder, _)) => Some(format!("{root}{folder}")),
        None => (!rest.is_empty()).then(|| root.to_owned()),
    }
}

/// The letter, in upper case, of a path that starts at the root of a drive.
pub(super) fn drive(path: &str) -> Option<char> {
    match path.as_bytes() {
        [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic() => {
            Some(char::from(letter.to_ascii_uppercase()))
        }
        _ => None,
    }
}

/// What a full path starts from, as [`Trail`] writes it, and the rest of it.
fn root_of(path: &str, form: PathForm) -> Option<(String, &str)> {
    if form == PathForm::Linux {
        return path.strip_prefix('/').map(|rest| ("/".to_owned(), rest));
    }
    // A final path begins with the prefix, under which Windows would apply no `..`.
    let bare = path.strip_prefix(r"\\?\").filter(|bare| drive(bare).is_some()).unwrap_or(path);
    if let Some(letter) = drive(bare) {
        return Some((format!(r"{letter}:\"), bare.get(3..)?));
    }
    let (host, share, rest) = share_of(path, form)?;
    Some((format!(r"\\{host}\{share}\"), rest))
}

/// Whether no name in Windows' form holds `c`. Git Bash's own programs put another character in its
/// place, a program of Windows takes a pattern or another stream of the same file for it.
const fn no_name_holds(c: char) -> bool {
    c.is_ascii_control() || matches!(c, '"' | '*' | ':' | '<' | '>' | '?' | '|')
}

#[cfg(test)]
mod tests;
