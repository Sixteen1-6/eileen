//! The entry points of the fuzz targets this crate owns (BUILD.md section 4.7): `resolve_reply`
//! (Resolve bridge replies) and `registry_reply` (MCP registry replies for `routes_lookup`).
//! Each returns `Err` naming the invariant an input broke, and its seed corpus replays in
//! `it::fuzz_corpus`. `resolve_reply` stays a stub until WP6 builds the bridge parser.

use std::sync::OnceLock;

use eileen_contracts::learn::PublisherKind;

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
