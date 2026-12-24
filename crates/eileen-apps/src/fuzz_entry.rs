//! The entry points of the fuzz targets this crate owns (BUILD.md section 4.7): `resolve_reply`
//! (Resolve bridge replies), `registry_reply` (MCP registry replies for `routes_lookup`) and
//! `media_link` (a link Eileen opens and the titles of its video). Each returns `Err` naming the
//! invariant an input broke, and its seed corpus replays in `it::fuzz_corpus`. `resolve_reply`
//! stays a stub until WP6 builds the bridge parser.

use std::sync::OnceLock;

use eileen_contracts::ids::WallTime;
use eileen_contracts::learn::PublisherKind;

use crate::media::{
    MAX_TITLE_CHARS, MAX_URL_BYTES, MediaHistory, shows_expected, titles_match, url_at,
    youtube_video_id,
};
use crate::routes::registry::{
    MAX_PACKAGES, MAX_REPLY_BYTES, MAX_SERVERS, MAX_TEXT_CHARS, version_ok,
};
use crate::routes::{
    AppVendors, Namespace, RegistryReplyError, VendorsError, parse_reply, split_name,
};

/// The app every registry seed is looked up for: the one whose maker the seeds test.
const APP: &str = "resolve";

/// The shipped vendors file, read once per process.
static VENDORS: OnceLock<Result<AppVendors, VendorsError>> = OnceLock::new();

/// One reply from the Resolve bridge. The stub accepts every input.
#[expect(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "a stub until WP6's bridge parser, whose checks can fail"
)]
pub fn resolve_reply(_data: &[u8]) -> Result<(), &'static str> {
    Ok(())
}

/// One reply from the MCP registry, parsed for Resolve. A refused reply is an ordinary case;
/// an accepted one must keep every entry's id, namespace and maker flag derived from the
/// verified name alone, and stay within the caps.
pub fn registry_reply(data: &[u8]) -> Result<(), &'static str> {
    let vendors = VENDORS
        .get_or_init(AppVendors::builtin)
        .as_ref()
        .map_err(|_| "the shipped app-vendors.toml does not load")?;
    let lookup = match (parse_reply(data, APP, vendors), data.len() > MAX_REPLY_BYTES) {
        (Err(RegistryReplyError::TooLarge { .. }), true) => return Ok(()),
        (_, true) => return Err("a reply over the cap was read"),
        (Err(RegistryReplyError::TooLarge { .. }), false) => {
            return Err("a reply under the cap was refused as too large");
        }
        (Err(_), false) => return Ok(()),
        (Ok(lookup), false) => lookup,
    };
    if lookup.output.servers.len() > MAX_SERVERS {
        return Err("a lookup returned more entries than the cap");
    }
    for server in &lookup.output.servers {
        let name = server.name.get();
        let (prefix, _) = split_name(name).ok_or("an entry kept a malformed server name")?;
        let version = server
            .registry_id
            .strip_prefix(name.as_str())
            .and_then(|rest| rest.strip_prefix('@'))
            .ok_or("a registry id is not the server name and version")?;
        if !version_ok(version) {
            return Err("a registry id kept a malformed version");
        }
        let namespace =
            Namespace::parse(prefix).ok_or("an entry kept an unverifiable namespace")?;
        if server.namespace != namespace.as_str() {
            return Err("an entry's namespace is not its server name's");
        }
        if server.from_app_vendor != vendors.is_vendor(APP, &namespace)
            || (server.from_app_vendor && namespace.kind() == PublisherKind::GitHub)
        {
            return Err("from_app_vendor came from somewhere but app-vendors.toml");
        }
        let texts = [&server.status, &server.description, &server.source_url];
        if texts.iter().any(|text| text.get().chars().count() > MAX_TEXT_CHARS)
            || server.packages.len() > MAX_PACKAGES
        {
            return Err("an entry kept text or packages past the caps");
        }
    }
    serde_json::to_vec(&lookup.output).map_err(|_| "a lookup does not serialize")?;
    Ok(())
}

/// A link, the title expected of it and the title a session showed, one a line. Only a link to
/// one of `YouTube`'s hosts may name a video, and it must open at the start asked for; titles
/// must match both ways round; and the history must offer the link only once a session showed
/// it, under a title that is safe to show.
pub fn media_link(data: &[u8]) -> Result<(), &'static str> {
    let Ok(text) = std::str::from_utf8(data) else { return Ok(()) };
    let mut lines = text.splitn(3, '\n');
    let link = lines.next().unwrap_or_default();
    let expected = lines.next().unwrap_or_default();
    let seen = lines.next().unwrap_or_default();

    let opened = url_at(link, Some(70));
    if let Some(id) = youtube_video_id(link) {
        let host = link.split(['/', '?', '#']).nth(2).unwrap_or_default().to_ascii_lowercase();
        let site = host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).unwrap_or(&host);
        if !["youtube.com", "youtube-nocookie.com", "youtu.be"].contains(&site) {
            return Err("a link to another site named a video");
        }
        if opened != format!("https://www.youtube.com/watch?v={id}&t=70s") {
            return Err("a link to a video did not open at the start asked for");
        }
    } else if opened != link {
        return Err("a link that names no video was changed");
    }
    if titles_match(expected, seen) != titles_match(seen, expected) {
        return Err("two titles match one way round only");
    }
    let paired = titles_match(expected, seen);
    if paired && !shows_expected(expected, seen) {
        return Err("a session with the title expected does not show it");
    }

    let mut history = MediaHistory::new();
    history.opened(link, "browser", Some(expected), &[], WallTime(1));
    if !history.refs(usize::MAX).is_empty() || !history.candidates().is_empty() {
        return Err("a link was offered before a session showed it");
    }
    history.seen(seen, "browser", None, WallTime(2));
    history.seen(seen, "browser", None, WallTime(3));
    let offered = history.refs(usize::MAX);
    let [entry] = offered.as_slice() else {
        return if offered.is_empty() { Ok(()) } else { Err("one title made two entries") };
    };
    let kept = !link.is_empty() && link.len() <= MAX_URL_BYTES;
    if entry.url.is_some() && !(kept && paired) {
        return Err("a link has a title that is not its own");
    }
    let video = youtube_video_id(link).is_some() || !link.to_ascii_lowercase().contains("youtu");
    if entry.url.is_none() && kept && paired && video {
        return Err("a link has no title although its own was shown");
    }
    if entry.title.is_empty()
        || entry.title.chars().count() > MAX_TITLE_CHARS
        || entry.title.chars().any(char::is_control)
    {
        return Err("a title is empty, too long or holds a control character");
    }
    Ok(())
}
