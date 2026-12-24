//! `eileen mesh list` and `eileen mesh forget`: the computers paired with this one.

use std::io::{self, Write as _};

use eileen_mesh::link::{Fingerprint, PublicKey};
use eileen_mesh::roster::{Paired, Roster};

use super::MeshError;
use super::folder::Folder;

/// `eileen mesh list`.
pub(super) fn list() -> Result<(), MeshError> {
    let shown = shown(Folder::usual()?.roster()?.as_ref());
    let printed = write!(io::stdout().lock(), "{shown}");
    printed.map_err(|error| MeshError::File { doing: "print the list", why: error.kind() })
}

/// `eileen mesh forget`.
pub(super) fn forget(name: &str) -> Result<(), MeshError> {
    let forgotten = forget_in(Folder::usual()?, name)?;
    let printed = writeln!(io::stdout().lock(), "{} is forgotten.", forgotten.label());
    printed.map_err(|error| MeshError::File { doing: "print what it did", why: error.kind() })
}

/// Forgets the computer called `name` in `folder`.
///
/// # Errors
///
/// When a node uses the folder, or `name` does not stand for one computer.
pub fn forget_in(folder: Folder, name: &str) -> Result<Paired, MeshError> {
    let held = folder.hold()?;
    let mut roster = held.roster()?;
    let forgotten = roster.forget(called(&roster, name)?)?;
    let kept = held.keep()(&roster.write());
    kept.map_err(|error| MeshError::File { doing: "write its Mesh file", why: error.kind() })?;
    Ok(forgotten)
}

/// The key of the one computer that `name` stands for: its name, in any case where that is enough,
/// or its fingerprint.
fn called(roster: &Roster, name: &str) -> Result<PublicKey, MeshError> {
    let paired = roster.paired();
    let mut same: Vec<_> = paired.iter().filter(|one| one.label() == name).collect();
    if same.is_empty() {
        let lower = name.to_lowercase();
        same.extend(paired.iter().filter(|one| one.label().to_lowercase() == lower));
    }
    if same.is_empty()
        && let Ok(print) = Fingerprint::parse(name)
    {
        same.extend(paired.iter().filter(|one| fingerprint(one) == Some(print)));
    }
    match same.as_slice() {
        [] => Err(MeshError::Unknown(name.to_owned())),
        [one] => one.key().ok_or_else(|| MeshError::NoKey(name.to_owned())),
        [..] => Err(MeshError::Several(name.to_owned())),
    }
}

fn fingerprint(paired: &Paired) -> Option<Fingerprint> {
    paired.key().map(|key| key.fingerprint())
}

/// What `eileen mesh list` prints.
#[must_use]
pub fn shown(roster: Option<&Roster>) -> String {
    let Some(roster) = roster.filter(|roster| !roster.paired().is_empty()) else {
        return "No computer is paired with this one. `eileen mesh pair` shows a code to type on \
                another.\n"
            .to_owned();
    };
    let own = roster.keys().public().fingerprint();
    let mut lines = vec![format!("This computer's fingerprint is {own}.")];
    for one in roster.paired() {
        let does = if one.home() {
            format!("starts agents on this computer, and is reached at {}", one.reach().join(", "))
        } else {
            "runs agents for this computer".to_owned()
        };
        let print = fingerprint(one).map_or_else(|| "none".to_owned(), |print| print.to_string());
        lines.push(format!("\n{}\n    {does}\n    fingerprint {print}", one.label()));
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer paired with those of `others`, each by its number.
    fn roster(others: &[(u8, &str, Option<&str>)]) -> Roster {
        let mut roster = Roster::new([0; 16], [200; 32]).unwrap();
        for (number, label, home) in others {
            roster.pair(key(*number), label, *home).unwrap();
        }
        roster
    }

    fn key(number: u8) -> PublicKey {
        Roster::new([number; 16], [number; 32]).unwrap().keys().public()
    }

    #[test]
    fn a_computer_is_called_by_its_name_or_its_fingerprint() {
        let roster = roster(&[(1, "Studio", None), (2, "studio", None), (3, "Laptop", None)]);
        let called = |name: &str| called(&roster, name);
        assert_eq!(called("Studio"), Ok(key(1)), "its exact name comes first");
        assert_eq!(called("studio"), Ok(key(2)));
        assert_eq!(called("LAPTOP"), Ok(key(3)));
        assert_eq!(called("STUDIO"), Err(MeshError::Several("STUDIO".to_owned())));
        assert_eq!(called("desk"), Err(MeshError::Unknown("desk".to_owned())));
        let print = key(2).fingerprint().to_string();
        assert_eq!(called(&print), Ok(key(2)));
        assert_eq!(called(&print.to_lowercase().replace('-', " ")), Ok(key(2)));
        let nobodys = key(9).fingerprint().to_string();
        assert_eq!(called(&nobodys), Err(MeshError::Unknown(nobodys)));
    }

    #[test]
    fn the_list_says_which_one_gives_the_orders() {
        let none = shown(None);
        assert!(none.contains("No computer is paired") && none == shown(Some(&roster(&[]))));
        let place = "192.0.2.7:46370";
        let list = shown(Some(&roster(&[(1, "studio", None), (2, "192.0.2.7", Some(place))])));
        let (own, [one, two]) = (key(200), [key(1), key(2)].map(|key| key.fingerprint()));
        let own = own.fingerprint();
        let expected = format!(
            "This computer's fingerprint is {own}.\n\
             \nstudio\n    runs agents for this computer\n    fingerprint {one}\n\
             \n192.0.2.7\n    starts agents on this computer, and is reached at {place}\n    \
             fingerprint {two}\n"
        );
        assert_eq!(list, expected);
    }
}
