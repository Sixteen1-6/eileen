//! What the `git_answer` fuzz target checks: the two answers of git that are read by their shape,
//! and which hold what a repository's settings and its index say.

use std::pin::pin;
use std::task::{Context, Poll, Waker};

use super::quiet::read_named;
use super::{MAX_OUTPUT_BYTES, read_entries};

/// Reads `data` as the names that `git config` gives and as the entries that `git ls-files` lists.
pub(crate) fn answer(data: &[u8]) -> Result<(), &'static str> {
    names(data)?;
    entries(data)
}

/// Every name is one that the answer holds, and one more setting is one more name.
fn names(data: &[u8]) -> Result<(), &'static str> {
    let named = read_named(data);
    let more = read_named(&[data, b"local\0filter.one more.clean\ncat\0"].concat());
    let Ok(mut named) = named else {
        let is_begun = data.last().is_some_and(|last| *last != 0);
        return if more.is_err() || is_begun || data.is_empty() {
            Ok(())
        } else {
            Err("a setting that follows makes an answer readable")
        };
    };
    let is_there = |section: &String| {
        section.ends_with('.') && data.windows(section.len()).any(|part| part == section.as_bytes())
    };
    if !named.sections.iter().all(is_there) {
        return Err("a name that git did not give");
    }
    named.sections.insert("filter.one more.".to_owned());
    if more.as_ref() == Ok(&named) { Ok(()) } else { Err("a name that was there is lost") }
}

/// The marks and the paths are those of a second reading, entry by entry.
fn entries(data: &[u8]) -> Result<(), &'static str> {
    let read = pin!(read_entries(Some(data)));
    let Poll::Ready(read) = read.poll(&mut Context::from_waker(Waker::noop())) else {
        return Err("bytes that are all there are waited for");
    };
    if data.len() > MAX_OUTPUT_BYTES {
        return Ok(());
    }
    let list = data.strip_suffix(b"\0");
    let listed = list.into_iter().flat_map(|list| list.split(|byte| *byte == 0));
    let has_paths = listed.clone().all(|entry| entry.contains(&b'\t'));
    let whole = data.is_empty() || (list.is_some() && has_paths);
    let Ok(read) = read else {
        return if whole { Err("a whole list is refused") } else { Ok(()) };
    };
    if !whole || read.cut {
        return Err("a list that was cut is taken for whole, or a whole one for cut");
    }
    let (mut marked, mut skipped, mut links) = (false, Vec::new(), Vec::new());
    for entry in listed {
        let tab = entry.iter().position(|byte| *byte == b'\t');
        let (about, path) = entry.split_at(tab.unwrap_or(entry.len()));
        marked |= matches!(about, [b'a'..=b'z', ..]);
        let path = path.get(1..).unwrap_or_default().to_vec();
        match about {
            [b'S', ..] => skipped.push(path),
            [_, _, b'1', b'6', b'0', b'0', b'0', b'0', ..] => links.push(path),
            _ => {}
        }
    }
    if (read.marked, read.skipped, read.links) == (marked, skipped, links) {
        Ok(())
    } else {
        Err("the entries are not what the list says")
    }
}
