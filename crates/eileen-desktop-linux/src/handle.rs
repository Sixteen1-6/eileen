//! An element's [`ElementHandle`]: its window's id and, as its `runtime_id`, the bus name and the
//! path of its object. So any process finds the same element from it again, and nobody keeps a table.
//!
//! What it rests on:
//!
//! - The bus gives no connection's name twice, so a handle outlives its app without meaning another.
//! - A path is one object's for as long as that is there. at-spi2-core's ATK bridge, which GTK 3,
//!   Firefox and Chromium are on the bus through, counts its objects up, and Qt does too: both start
//!   again only after 2^31 or more. GTK 4 draws a UUID for each. Read in their sources (at-spi2-core
//!   2.60, Qt 6.10, GTK 4.22), not tried.
//! - A toolkit can put another object in the place of one, for the same thing on the screen. Then
//!   the handle names nothing, and the window is read again.
//!
//! The words are a version, how many bytes the name and the path have, and those bytes, four to a
//! word, the first lowest and the last word filled up with zeros. A handle comes back from Eileen's
//! callers, so [`object_of`] takes only what [`handle_of`] makes.

use eileen_platform::{ElementHandle, PlatformError};
use zbus::ObjectPath;

use crate::atspi::ObjectRef;

const VERSION: i32 = 1;

/// The handle of `object`, an element of the window `hwnd`.
#[must_use]
pub fn handle_of(hwnd: i64, object: &ObjectRef) -> ElementHandle {
    let (bus, path) = (object.bus.as_bytes(), object.path.as_bytes());
    // The bus takes no message near 2^31 bytes, so no path has as many.
    let length = |bytes: &[u8]| i32::try_from(bytes.len()).unwrap_or(i32::MAX);
    let mut runtime_id = vec![VERSION, length(bus), length(path)];
    runtime_id.extend([bus, path].concat().chunks(4).map(|chunk| {
        let mut word = [0_u8; 4];
        word.iter_mut().zip(chunk).for_each(|(to, from)| *to = *from);
        i32::from_le_bytes(word)
    }));
    ElementHandle { hwnd, runtime_id }
}

/// The object that `handle` names. One that [`handle_of`] does not make is
/// [`PlatformError::Invalid`].
pub fn object_of(handle: &ElementHandle) -> Result<ObjectRef, PlatformError> {
    let object = match handle.runtime_id.as_slice() {
        [VERSION, bus, path, words @ ..] => named(*bus, *path, words),
        _ => None,
    };
    object.filter(|object| handle_of(handle.hwnd, object) == *handle).ok_or_else(|| {
        PlatformError::Invalid { what: "element handle", detail: "it names no element".to_owned() }
    })
}

/// The object whose name and path have `bus` and `path` bytes, and are at the start of `words`.
fn named(bus: i32, path: i32, words: &[i32]) -> Option<ObjectRef> {
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let (bus, rest) = bytes.split_at_checked(usize::try_from(bus).ok()?)?;
    let path = std::str::from_utf8(rest.get(..usize::try_from(path).ok()?)?).ok()?;
    ObjectRef::new(std::str::from_utf8(bus).ok()?, &ObjectPath::try_from(path).ok()?)
}

#[cfg(test)]
mod tests {
    use eileen_platform::{ElementHandle, PlatformError};
    use zbus::OwnedObjectPath;
    use zbus::names::OwnedUniqueName;

    use super::{ObjectRef, handle_of, object_of};

    fn object(bus: &str, path: &str) -> ObjectRef {
        let bus = OwnedUniqueName::try_from(bus).unwrap();
        ObjectRef { bus, path: OwnedObjectPath::try_from(path).unwrap() }
    }

    #[test]
    fn a_handle_names_its_window_and_its_object() {
        for (bus, path) in [
            (":1.42", "/org/a11y/atspi/accessible/17"),
            (":1.4", "/org/a11y/atspi/accessible/17"),
            (":1.42", "/org/a11y/atspi/accessible/1"),
            (":1.1", "/"),
        ] {
            let element = object(bus, path);
            let handle = handle_of(7, &element);
            assert_eq!(handle.hwnd, 7);
            assert_eq!(object_of(&handle), Ok(element), "{bus} {path}");
        }
        let words = [1, 4, 2, i32::from_le_bytes(*b":1.1"), i32::from_le_bytes(*b"/x\0\0")];
        assert_eq!(handle_of(7, &object(":1.1", "/x")).runtime_id, words, "in every process");
    }

    #[test]
    fn a_handle_that_was_not_made_here_is_invalid() {
        let good = [1, 4, 2, i32::from_le_bytes(*b":1.1"), i32::from_le_bytes(*b"/x\0\0")];
        let changed = |at: usize, word| {
            let mut words = good.to_vec();
            words[at] = word;
            words
        };
        for (runtime_id, why) in [
            (vec![], "nothing"),
            (vec![1, 4], "no path"),
            (changed(0, 2), "another version"),
            (changed(1, -1), "a length below zero"),
            (changed(2, i32::MAX), "a length past its end"),
            (changed(2, 1), "a path that is shorter than what is there"),
            (changed(3, i32::from_le_bytes(*b"org.")), "a name that any process can take"),
            (changed(4, i32::from_le_bytes(*b"x/\0\0")), "no path"),
            (changed(4, i32::from_le_bytes(*b"/x\0y")), "something after its end"),
            ([&good[..], &[0]].concat(), "a word too many"),
        ] {
            let found = object_of(&ElementHandle { hwnd: 7, runtime_id });
            assert!(matches!(found, Err(PlatformError::Invalid { .. })), "{why}: {found:?}");
        }
        let null = handle_of(7, &object(":1.1", "/org/a11y/atspi/null"));
        assert!(object_of(&null).is_err(), "the null reference");
    }
}
