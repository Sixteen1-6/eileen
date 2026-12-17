//! The registry query and the parser of its reply, the `registry_reply` fuzz target's subject
//! (BUILD.md sections 2.5 and 4.7).
//!
//! The reply follows the registry's v0.1 API: a `servers` list whose entries each hold a
//! `server` object (the publisher's `server.json`) and the registry's own `_meta` block
//! (`io.modelcontextprotocol.registry/official`), beside a `metadata` object. Each entry is
//! read on its own, so one malformed entry drops only itself. Every field taken from
//! `server.json` stays `Untrusted`, because anyone can publish there; only the namespace is
//! verified, and Eileen derives the publisher from it alone.
//!
//! The registry's `_meta` block is its own bookkeeping, never an endorsement. Since the
//! 2025-12-11 schema it is also the only place an entry's status appears, so `status` is the one
//! field read from it. `isLatest` is never read: the query asks for `version=latest` instead.

use std::collections::BTreeSet;

use eileen_contracts::ids::Untrusted;
use eileen_contracts::tools::worker::{RegistryPackage, RegistryServer, RoutesLookupOutput};
use serde::Deserialize;
use serde_json::Value;

use super::namespace::{Namespace, split_name};
use super::vendors::AppVendors;

/// The one host `routes_lookup` may call in v0.1.
pub const REGISTRY_HOST: &str = "registry.modelcontextprotocol.io";
/// The largest reply read; `curl.exe` gets the same cap.
pub const MAX_REPLY_BYTES: usize = 256 * 1024;
/// The most entries one lookup returns, and the page size it asks for.
pub const MAX_SERVERS: usize = 30;
/// The most packages kept per entry.
pub const MAX_PACKAGES: usize = 8;
/// The most characters kept of a description, URL, status or package field.
pub const MAX_TEXT_CHARS: usize = 300;
/// The longest search term: an app-index key.
const MAX_SEARCH_LEN: usize = 64;
/// The longest version kept in a registry id.
const MAX_VERSION_LEN: usize = 64;
/// The status used when the reply gives none.
const UNKNOWN_STATUS: &str = "unknown";

/// Why a registry reply was refused as a whole.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryReplyError {
    /// The reply is over [`MAX_REPLY_BYTES`].
    #[error("the registry reply is {len} bytes, over the {MAX_REPLY_BYTES}-byte cap")]
    TooLarge {
        /// Its length.
        len: usize,
    },
    /// The reply is not JSON.
    #[error("the registry reply is not JSON: {0}")]
    NotJson(String),
    /// The reply is JSON without a `servers` list.
    #[error("the registry reply has no `servers` list")]
    NoServers,
}

/// What one reply gave: the entries for the worker, and how many were dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    /// The entries, in the registry's order, at most [`MAX_SERVERS`].
    pub output: RoutesLookupOutput,
    /// Entries dropped for a malformed name, namespace or version, as repeats, or past the cap.
    pub dropped: usize,
}

/// The query URL for an app-index key, or `None` for a key that is not lowercase letters,
/// digits and hyphens, so nothing a worker typed reaches the command line.
#[must_use]
pub fn query_url(app: &str) -> Option<String> {
    let key_ok = !app.is_empty()
        && app.len() <= MAX_SEARCH_LEN
        && app.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    key_ok.then(|| {
        format!(
            "https://{REGISTRY_HOST}/v0.1/servers?search={app}&version=latest&limit={MAX_SERVERS}"
        )
    })
}

/// Parses a registry reply for `app`, deciding `from_app_vendor` from `vendors` alone.
pub fn parse_reply(
    data: &[u8],
    app: &str,
    vendors: &AppVendors,
) -> Result<Lookup, RegistryReplyError> {
    if data.len() > MAX_REPLY_BYTES {
        return Err(RegistryReplyError::TooLarge { len: data.len() });
    }
    let reply: Value = serde_json::from_slice(data)
        .map_err(|error| RegistryReplyError::NotJson(error.to_string()))?;
    let entries =
        reply.get("servers").and_then(Value::as_array).ok_or(RegistryReplyError::NoServers)?;
    let mut servers = Vec::new();
    let mut seen = BTreeSet::new();
    let mut dropped = 0;
    for entry in entries {
        let server = (servers.len() < MAX_SERVERS)
            .then(|| read_entry(entry, app, vendors))
            .flatten()
            .filter(|server| seen.insert(server.registry_id.clone()));
        match server {
            Some(server) => servers.push(server),
            None => dropped += 1,
        }
    }
    Ok(Lookup { output: RoutesLookupOutput { servers }, dropped })
}

/// The registry id of an entry: its server name and version, `<name>@<version>`.
#[must_use]
pub fn registry_id(name: &str, version: &str) -> String {
    format!("{name}@{version}")
}

/// Whether a version can stand in a registry id: ASCII letters, digits, `.`, `+` and `-`,
/// starting with a letter or digit, at most 64 characters.
#[must_use]
pub fn version_ok(version: &str) -> bool {
    version.len() <= MAX_VERSION_LEN
        && version.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
}

/// One entry of the reply, as far as Eileen reads it.
#[derive(Deserialize)]
struct Entry {
    server: ServerJson,
    #[serde(rename = "_meta")]
    meta: Option<EntryMeta>,
}

/// The registry's own `_meta` block on an entry.
#[derive(Deserialize)]
struct EntryMeta {
    #[serde(rename = "io.modelcontextprotocol.registry/official")]
    bookkeeping: Option<Bookkeeping>,
}

/// The one bookkeeping field Eileen reads.
#[derive(Deserialize)]
struct Bookkeeping {
    status: Option<String>,
}

/// The fields of `server.json` Eileen reads; the rest are ignored.
#[derive(Deserialize)]
struct ServerJson {
    name: String,
    version: String,
    description: Option<String>,
    /// Where schemas before 2025-12-11 put the status.
    status: Option<String>,
    repository: Option<Repository>,
    #[serde(default)]
    packages: Vec<Value>,
}

/// `server.json`'s repository.
#[derive(Deserialize)]
struct Repository {
    url: Option<String>,
}

/// One package of `server.json`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackageJson {
    registry_type: String,
    identifier: String,
    version: String,
}

/// One entry, or `None` when its name, namespace or version is malformed.
fn read_entry(entry: &Value, app: &str, vendors: &AppVendors) -> Option<RegistryServer> {
    let Entry { server, meta } = Entry::deserialize(entry).ok()?;
    let (namespace, _) = split_name(&server.name)?;
    let namespace = Namespace::parse(namespace)?;
    if !version_ok(&server.version) {
        return None;
    }
    let status = meta
        .and_then(|meta| meta.bookkeeping)
        .and_then(|bookkeeping| bookkeeping.status)
        .or(server.status)
        .unwrap_or_else(|| UNKNOWN_STATUS.to_owned());
    let packages = server
        .packages
        .iter()
        .filter_map(|package| PackageJson::deserialize(package).ok())
        .take(MAX_PACKAGES)
        .map(|package| RegistryPackage {
            registry_type: capped(&package.registry_type),
            identifier: capped(&package.identifier),
            version: capped(&package.version),
        })
        .collect();
    Some(RegistryServer {
        registry_id: registry_id(&server.name, &server.version),
        from_app_vendor: vendors.is_vendor(app, &namespace),
        namespace: namespace.as_str().to_owned(),
        name: Untrusted::new(server.name),
        status: capped(&status),
        description: capped(server.description.as_deref().unwrap_or_default()),
        source_url: capped(
            server.repository.and_then(|repo| repo.url).as_deref().unwrap_or_default(),
        ),
        packages,
    })
}

/// Untrusted text cut to [`MAX_TEXT_CHARS`] characters.
fn capped(text: &str) -> Untrusted<String> {
    Untrusted::new(text.chars().take(MAX_TEXT_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        AppVendors, MAX_REPLY_BYTES, MAX_SERVERS, MAX_TEXT_CHARS, RegistryReplyError, parse_reply,
        query_url, version_ok,
    };

    fn entry(name: &str, version: &str) -> serde_json::Value {
        json!({
            "server": {
                "name": name,
                "version": version,
                "description": "Drive DaVinci Resolve.",
                "repository": { "url": "https://github.com/someone/resolve-mcp", "source": "github" },
                "packages": [{
                    "registryType": "npm",
                    "identifier": "resolve-mcp",
                    "version": version,
                    "transport": { "type": "stdio" }
                }]
            },
            "_meta": { "io.modelcontextprotocol.registry/official": {
                "status": "active",
                "publishedAt": "2026-11-04T01:38:41Z",
                "isLatest": true
            } }
        })
    }

    fn parse(reply: &serde_json::Value) -> super::Lookup {
        let vendors = AppVendors::builtin().unwrap();
        parse_reply(reply.to_string().as_bytes(), "resolve", &vendors).unwrap()
    }

    #[test]
    fn a_squatter_and_the_maker_are_told_apart() {
        let reply = json!({ "servers": [
            entry("io.github.someone/resolve-mcp", "1.2.0"),
            entry("com.blackmagicdesign/resolve-mcp", "21.1.0"),
        ], "metadata": { "count": 2 } });
        let lookup = parse(&reply);
        assert_eq!(lookup.dropped, 0);
        let [squatter, maker] = lookup.output.servers.as_slice() else { panic!("two entries") };
        assert_eq!(squatter.registry_id, "io.github.someone/resolve-mcp@1.2.0");
        assert_eq!(squatter.namespace, "io.github.someone");
        assert!(!squatter.from_app_vendor, "a GitHub user is never the maker");
        assert_eq!(maker.namespace, "com.blackmagicdesign");
        assert!(maker.from_app_vendor);
        assert_eq!(maker.status.get(), "active");
        assert_eq!(maker.source_url.get(), "https://github.com/someone/resolve-mcp");
        let package = &maker.packages[0];
        assert_eq!(
            (package.registry_type.get().as_str(), package.version.get().as_str()),
            ("npm", "21.1.0")
        );
    }

    #[test]
    fn nothing_in_the_bookkeeping_block_but_status_is_read() {
        let mut claims = entry("io.github.someone/resolve-mcp", "1.0.0");
        claims["_meta"]["io.modelcontextprotocol.registry/official"] = json!({
            "status": "deprecated", "official": true, "verified": true, "vendor": "Blackmagic Design"
        });
        claims["server"]["_meta"] = json!({ "official": true });
        let lookup = parse(&json!({ "servers": [claims] }));
        let server = &lookup.output.servers[0];
        assert!(!server.from_app_vendor, "no claim makes a GitHub user the maker");
        assert_eq!(server.status.get(), "deprecated");
        let shown = serde_json::to_string(&lookup.output).unwrap();
        assert!(!shown.contains("official"), "{shown}");
    }

    #[test]
    fn status_falls_back_to_the_older_schema_then_unknown() {
        let mut older = entry("com.example/old", "0.1.0");
        older["_meta"] = json!({});
        older["server"]["status"] = json!("active");
        let mut none = entry("com.example/none", "0.1.0");
        none.as_object_mut().unwrap().remove("_meta");
        let lookup = parse(&json!({ "servers": [older, none] }));
        let statuses: Vec<_> =
            lookup.output.servers.iter().map(|s| s.status.get().as_str()).collect();
        assert_eq!(statuses, ["active", "unknown"]);
    }

    #[test]
    fn malformed_entries_drop_alone() {
        let mut no_version = entry("com.example/a", "1.0.0");
        no_version["server"].as_object_mut().unwrap().remove("version");
        let mut bad_package = entry("com.example/b", "1.0.0");
        bad_package["server"]["packages"] = json!([{ "registryType": 7 }, { "registryType": "pypi", "identifier": "b", "version": "1.0.0" }]);
        let remote_only = json!({ "server": { "name": "com.example/c", "version": "2.0.0",
            "remotes": [{ "type": "streamable-http", "url": "https://example.com/mcp" }] } });
        let reply = json!({ "servers": [
            entry("no-slash", "1.0.0"),
            entry("io.github.a.b/x", "1.0.0"),
            entry("com.example/v", "^1.0.0"),
            no_version,
            json!("not an object"),
            bad_package,
            remote_only,
            entry("com.example/c", "2.0.0"),
        ] });
        let lookup = parse(&reply);
        let ids: Vec<_> = lookup.output.servers.iter().map(|s| s.registry_id.as_str()).collect();
        assert_eq!(ids, ["com.example/b@1.0.0", "com.example/c@2.0.0"]);
        assert_eq!(lookup.dropped, 6, "five malformed and one repeat");
        assert_eq!(lookup.output.servers[0].packages.len(), 1, "the bad package alone is dropped");
        assert!(lookup.output.servers[1].packages.is_empty(), "remote-only: no package");
        assert_eq!(lookup.output.servers[1].description.get(), "", "no description");
    }

    #[test]
    fn replies_are_capped_before_and_after_parsing() {
        let vendors = AppVendors::builtin().unwrap();
        let big = vec![b' '; MAX_REPLY_BYTES + 1];
        assert_eq!(
            parse_reply(&big, "resolve", &vendors),
            Err(RegistryReplyError::TooLarge { len: MAX_REPLY_BYTES + 1 })
        );
        assert!(matches!(
            parse_reply(b"{", "resolve", &vendors),
            Err(RegistryReplyError::NotJson(_))
        ));
        assert_eq!(
            parse_reply(b"{\"servers\":{}}", "resolve", &vendors),
            Err(RegistryReplyError::NoServers)
        );

        let many: Vec<_> =
            (0..MAX_SERVERS + 5).map(|i| entry(&format!("com.example/s{i}"), "1.0.0")).collect();
        let lookup = parse(&json!({ "servers": many }));
        assert_eq!((lookup.output.servers.len(), lookup.dropped), (MAX_SERVERS, 5));

        let mut long = entry("com.example/long", "1.0.0");
        long["server"]["description"] = json!("d".repeat(MAX_TEXT_CHARS * 2));
        let lookup = parse(&json!({ "servers": [long] }));
        assert_eq!(lookup.output.servers[0].description.get().chars().count(), MAX_TEXT_CHARS);
    }

    #[test]
    fn the_query_takes_only_an_app_key() {
        assert_eq!(
            query_url("resolve").as_deref(),
            Some(
                "https://registry.modelcontextprotocol.io/v0.1/servers?search=resolve&version=latest&limit=30"
            )
        );
        for bad in ["", "Resolve", "resolve&limit=1000", "a b", "resolve\n", &"x".repeat(65)] {
            assert_eq!(query_url(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn versions_in_ids_are_plain() {
        for good in ["1.0.0", "21.1.0-beta.2+build.7", "2024.01.15", "v2"] {
            assert!(version_ok(good), "{good}");
        }
        for bad in ["", "^1.0.0", "-1", "1.0.0 ", "1/0", "latest@x", &"1".repeat(65)] {
            assert!(!version_ok(bad), "{bad:?}");
        }
    }
}
