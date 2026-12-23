//! A bookmark's path: its `href`, which must be a `file:` URI with no host or `localhost`
//! (RFC 8089, <https://www.rfc-editor.org/rfc/rfc8089>). It is read as `GLib`'s
//! `g_filename_from_uri` reads it
//! (<https://gitlab.gnome.org/GNOME/glib/-/blob/main/glib/gconvert.c>): a query or fragment
//! (`?`, `#`) is dropped, the rest is percent-decoded, and a NUL, escaped or not, an escaped `/`
//! or a bad escape makes it unusable. A path that is not UTF-8 is skipped rather than altered,
//! because the trait holds a `String`. Other schemes (`sftp:`, `smb:`, `trash:`) are remote, and
//! so is a host naming this machine: knowing it is this one would mean reading the machine's name.
//!
//! [`file_uri`] goes the other way, as `g_filename_to_uri` does, for the thumbnail cache, which
//! names a thumbnail after its file's URI: one spelling differs from the writer's, and the
//! thumbnail is not found.

use std::fmt::Write as _;

/// The local path a `file:` URI names, read as `GLib`'s `g_filename_from_uri` reads it: without
/// its query or fragment, and percent-decoded. `None` for another scheme, a host other than
/// `localhost`, a NUL, an escaped `/`, a bad escape, or a path that is not UTF-8.
pub(super) fn local_path(uri: &str) -> Option<String> {
    let (scheme, rest) = uri.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    // A query or a fragment is not part of the path; `GLib` writes `?` and `#` escaped.
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    // What follows the path's first slash.
    let path = match rest.strip_prefix("//") {
        Some(after) => {
            let (host, path) = after.split_once('/')?;
            if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
                return None;
            }
            path
        }
        None => rest.strip_prefix('/')?,
    };
    let mut bytes = Vec::with_capacity(path.len() + 1);
    bytes.push(b'/');
    let mut rest = path.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        // XML allows no NUL, but quick-xml passes one on, and no file name holds one.
        if byte == 0 {
            return None;
        }
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let [high, low, tail @ ..] = rest else {
            return None;
        };
        let value = (hex(*high)? << 4) | hex(*low)?;
        // No file name holds a slash or a NUL.
        if value == b'/' || value == 0 {
            return None;
        }
        bytes.push(value);
        rest = tail;
    }
    String::from_utf8(bytes).ok()
}

/// The `file:` URI of an absolute path, as `GLib`'s `g_filename_to_uri` writes it with no host:
/// `file://`, then the path with every byte percent-encoded, in uppercase hexadecimal, but
/// ASCII letters and digits and `!$&'()*+,-./:=@_~`, the bytes `GLib`'s table lets a path keep.
/// `None` for a path that is not absolute, which `GLib` refuses too.
pub(crate) fn file_uri(path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return None;
    }
    let mut uri = String::with_capacity(path.len() + 7);
    uri.push_str("file://");
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"!$&'()*+,-./:=@_~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ignored = write!(uri, "%{byte:02X}");
        }
    }
    Some(uri)
}

/// The value of a hexadecimal digit.
const fn hex(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{file_uri, local_path};

    #[test]
    fn file_uris_decode_to_local_paths() {
        let path = |uri: &str| local_path(uri);
        assert_eq!(
            path("file:///home/sam/a%20b.odt").as_deref(),
            Some("/home/sam/a b.odt"),
            "a space"
        );
        assert_eq!(
            path("file://localhost/home/sam/x").as_deref(),
            Some("/home/sam/x"),
            "localhost"
        );
        assert_eq!(path("file://LocalHost/x").as_deref(), Some("/x"), "the host without case");
        assert_eq!(path("FILE:///x").as_deref(), Some("/x"), "the scheme without case");
        assert_eq!(path("file:/home/sam/x").as_deref(), Some("/home/sam/x"), "one slash, as GLib");
        assert_eq!(
            path("file:///home/sam/R%C3%A9sum%C3%A9%2b.pdf").as_deref(),
            Some("/home/sam/Résumé+.pdf"),
            "escaped UTF-8 and a lowercase escape"
        );
        assert_eq!(
            path("file:///home/sam/Résumé.pdf").as_deref(),
            Some("/home/sam/Résumé.pdf"),
            "raw UTF-8"
        );
        assert_eq!(path("file:///a?b").as_deref(), Some("/a"), "a query is dropped, as GLib does");
        assert_eq!(path("file:///a#b").as_deref(), Some("/a"), "and so is a fragment");
        assert_eq!(
            path("file:///a%3Fb%23c").as_deref(),
            Some("/a?b#c"),
            "an escaped question mark and hash are part of the name"
        );
        for uri in [
            "sftp://nas.local/srv/x",
            "smb://nas.local/public/x",
            "trash:///x",
            "https://example.org/x",
            "file://nas.local/home/sam/x",
            "file:relative/x",
            "file:",
            "file://",
            "file:///a%2Fb",
            "file:///a%2fb",
            "file:///a%00b",
            "file:///a\0b",
            "file:///a%zz",
            "file:///a%2",
            "file:///a%",
            "file://localhost?query",
            "file:///%FF",
            "no scheme",
        ] {
            assert_eq!(path(uri), None, "{uri:?} names no local path");
        }
    }

    #[test]
    fn paths_encode_to_the_uris_glib_writes() {
        // Each as `gio info` (GLib 2.80.0, Ubuntu 24.04) gives the `uri` of a file of that name.
        let uris = [
            ("/home/sam/a b", "file:///home/sam/a%20b"),
            ("/home/sam/!$&'()*+,-.:=@_~", "file:///home/sam/!$&'()*+,-.:=@_~"),
            ("/home/sam/\"#%;<>?", "file:///home/sam/%22%23%25%3B%3C%3E%3F"),
            ("/home/sam/[\\]^`{|}", "file:///home/sam/%5B%5C%5D%5E%60%7B%7C%7D"),
            ("/home/sam/Résumé.pdf", "file:///home/sam/R%C3%A9sum%C3%A9.pdf"),
            ("/home/sam/tab\there", "file:///home/sam/tab%09here"),
            ("/home/sam/del\u{7f}x", "file:///home/sam/del%7Fx"),
            ("/", "file:///"),
        ];
        for (path, uri) in uris {
            assert_eq!(file_uri(path).as_deref(), Some(uri), "{path:?}");
        }
        for relative in ["", "home/sam/x", "./x", "~/x"] {
            assert_eq!(file_uri(relative), None, "{relative:?} is not absolute");
        }
    }

    proptest! {
        #[test]
        fn a_paths_uri_reads_back_as_the_path(path in "/[^\\x00]{0,40}") {
            prop_assert_eq!(local_path(&file_uri(&path).unwrap()), Some(path));
        }
    }
}
