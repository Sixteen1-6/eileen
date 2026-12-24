//! The addresses of the registry's pages and the parser of its replies, the `registry_reply` fuzz
//! target's subject (BUILD.md sections 2.5 and 4.7).
//!
//! The reply follows the registry's v0.1 API: a `servers` list whose entries each hold a
//! `server` object (the publisher's `server.json`) and the registry's own `_meta` block
//! (`io.modelcontextprotocol.registry/official`), beside a `metadata` object with the cursor of
//! the next page. Each entry is read on its own, so one malformed entry drops only itself. Every
//! field taken from `server.json` stays `Untrusted`, because anyone can publish there; only the
//! namespace is verified, and Eileen derives the publisher from it alone.
//!
//! The registry's `_meta` block is its own bookkeeping, never an endorsement. Since the
//! 2025-12-11 schema it is also the only place an entry's status appears, so `status` is the one
//! field read from it. `isLatest` is never read: the query asks for `version=latest` instead.

use std::fmt::Write as _;

use eileen_contracts::ids::Untrusted;
use eileen_contracts::tools::worker::{RegistryPackage, RegistryServer};
use serde::Deserialize;
use serde_json::Value;

use super::namespace::{Namespace, split_name};
use super::vendors::AppVendors;

/// The one host `routes_lookup` may call in v0.1.
pub const REGISTRY_HOST: &str = "registry.modelcontextprotocol.io";
/// The largest reply read, which is one page; curl gets the same cap. Of the pages read on
/// 2026-12-24, the largest had 130 KB.
pub const MAX_REPLY_BYTES: usize = 256 * 1024;
/// How many entries a page holds: the most the registry gives.
pub const PAGE_SIZE: usize = 100;
/// The most packages kept per entry.
pub const MAX_PACKAGES: usize = 8;
/// The most characters kept of a description, URL, status or package field.
pub const MAX_TEXT_CHARS: usize = 300;
/// The shortest search term the registry takes; it answers a shorter one with an error.
const MIN_SEARCH_LEN: usize = 3;
/// The longest search term: an app-index key.
const MAX_SEARCH_LEN: usize = 64;
/// The longest cursor followed, in bytes. The registry's is a server's name, a colon and its
/// version, which it limits to 200 and 255 characters: at most 1,221 bytes.
const MAX_CURSOR_BYTES: usize = 2 * 1024;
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

/// The address of one page of a search. Only this module builds one, from a checked app key and
/// an encoded cursor, so nothing a worker or a publisher typed gets out of its place in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageUrl(String);

impl PageUrl {
    /// The page of the search for an app-index key that starts after `cursor`, or the first.
    /// `None` for a key that is not 3 to 64 lowercase letters, digits and hyphens, and for a
    /// cursor longer than any the registry should give.
    pub(super) fn new(app: &str, cursor: Option<&str>) -> Option<Self> {
        let key_ok = (MIN_SEARCH_LEN..=MAX_SEARCH_LEN).contains(&app.len())
            && app.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !key_ok || cursor.is_some_and(|cursor| cursor.len() > MAX_CURSOR_BYTES) {
            return None;
        }
        let mut url = format!(
            "https://{REGISTRY_HOST}/v0.1/servers?search={app}&version=latest&limit={PAGE_SIZE}"
        );
        if let Some(cursor) = cursor {
            url.push_str("&cursor=");
            for byte in cursor.bytes() {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    url.push(char::from(byte));
                } else {
                    // Writing to a `String` cannot fail.
                    let _ignored = write!(url, "%{byte:02X}");
                }
            }
        }
        Some(Self(url))
    }

    /// The address.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One page of a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Page {
    /// Its entries, in the registry's order.
    pub entries: Vec<Listed>,
    /// How many entries had a malformed name, namespace or version.
    pub malformed: usize,
    /// The cursor of the next page, as the registry gave it, when there is one.
    pub cursor: Option<String>,
}

/// One entry of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Listed {
    /// What the worker gets of it.
    pub server: RegistryServer,
    /// Its title, at most [`MAX_TEXT_CHARS`] characters, which only its place in the list goes
    /// by: the worker's reply has no field for it.
    pub title: Untrusted<String>,
}

/// Parses one page of the reply for `app`, deciding `from_app_vendor` from `vendors` alone.
pub(super) fn parse_page(
    data: &[u8],
    app: &str,
    vendors: &AppVendors,
) -> Result<Page, RegistryReplyError> {
    if data.len() > MAX_REPLY_BYTES {
        return Err(RegistryReplyError::TooLarge { len: data.len() });
    }
    let reply: Value = serde_json::from_slice(data)
        .map_err(|error| RegistryReplyError::NotJson(error.to_string()))?;
    let listed =
        reply.get("servers").and_then(Value::as_array).ok_or(RegistryReplyError::NoServers)?;
    let entries: Vec<_> =
        listed.iter().filter_map(|entry| read_entry(entry, app, vendors)).collect();
    let cursor = reply.pointer("/metadata/nextCursor").and_then(Value::as_str);
    Ok(Page {
        malformed: listed.len() - entries.len(),
        entries,
        cursor: cursor.filter(|cursor| !cursor.is_empty()).map(str::to_owned),
    })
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
    title: Option<String>,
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
fn read_entry(entry: &Value, app: &str, vendors: &AppVendors) -> Option<Listed> {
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
    let title = capped(server.title.as_deref().unwrap_or_default());
    let server = RegistryServer {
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
    };
    Some(Listed { server, title })
}

/// Untrusted text cut to [`MAX_TEXT_CHARS`] characters.
fn capped(text: &str) -> Untrusted<String> {
    Untrusted::new(text.chars().take(MAX_TEXT_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        AppVendors, MAX_CURSOR_BYTES, MAX_PACKAGES, MAX_REPLY_BYTES, MAX_TEXT_CHARS, Page, PageUrl,
        RegistryReplyError, parse_page, version_ok,
    };

    const FIRST_PAGE: &str = "https://registry.modelcontextprotocol.io/v0.1/servers?search=resolve&version=latest&limit=100";

    fn entry(name: &str, version: &str) -> serde_json::Value {
        json!({
            "server": {
                "name": name,
                "version": version,
                "title": "Resolve",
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

    fn parse(reply: &serde_json::Value) -> Page {
        let vendors = AppVendors::builtin().unwrap();
        parse_page(reply.to_string().as_bytes(), "resolve", &vendors).unwrap()
    }

    #[test]
    fn a_squatter_and_the_maker_are_told_apart() {
        let page = parse(&json!({ "servers": [
            entry("io.github.someone/resolve-mcp", "1.2.0"),
            entry("com.blackmagicdesign/resolve-mcp", "21.1.0"),
        ], "metadata": { "count": 2 } }));
        assert_eq!((page.malformed, page.cursor), (0, None));
        let [squatter, maker] = page.entries.as_slice() else { panic!("two entries") };
        assert_eq!(squatter.server.registry_id, "io.github.someone/resolve-mcp@1.2.0");
        assert_eq!(squatter.server.namespace, "io.github.someone");
        assert!(!squatter.server.from_app_vendor, "a GitHub user is never the maker");
        assert_eq!(maker.title.get(), "Resolve");
        let maker = &maker.server;
        assert_eq!(maker.namespace, "com.blackmagicdesign");
        assert!(maker.from_app_vendor);
        assert_eq!(maker.status.get(), "active");
        assert_eq!(maker.description.get(), "Drive DaVinci Resolve.");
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
        let page = parse(&json!({ "servers": [claims] }));
        let server = &page.entries[0].server;
        assert!(!server.from_app_vendor, "no claim makes a GitHub user the maker");
        assert_eq!(server.status.get(), "deprecated");
        let shown = serde_json::to_string(server).unwrap();
        assert!(!shown.contains("official"), "{shown}");
    }

    #[test]
    fn status_falls_back_to_the_older_schema_then_unknown() {
        let mut older = entry("com.example/old", "0.1.0");
        older["_meta"] = json!({});
        older["server"]["status"] = json!("active");
        let mut none = entry("com.example/none", "0.1.0");
        none.as_object_mut().unwrap().remove("_meta");
        let page = parse(&json!({ "servers": [older, none] }));
        let statuses: Vec<_> =
            page.entries.iter().map(|entry| entry.server.status.get().as_str()).collect();
        assert_eq!(statuses, ["active", "unknown"]);
    }

    #[test]
    fn malformed_entries_drop_alone() {
        let mut no_version = entry("com.example/a", "1.0.0");
        no_version["server"].as_object_mut().unwrap().remove("version");
        let mut bad_package = entry("com.example/b", "1.0.0");
        bad_package["server"]["packages"] = json!([
            { "registryType": 7 },
            { "registryType": "pypi", "identifier": "b", "version": "1.0.0" },
        ]);
        let remote_only = json!({ "server": { "name": "com.example/c", "version": "2.0.0",
            "remotes": [{ "type": "streamable-http", "url": "https://example.com/mcp" }] } });
        let page = parse(&json!({ "servers": [
            entry("no-slash", "1.0.0"),
            entry("io.github.a.b/x", "1.0.0"),
            entry("com.example/v", "^1.0.0"),
            no_version,
            json!("not an object"),
            bad_package,
            remote_only,
        ] }));
        assert_eq!(page.malformed, 5);
        let [bad_package, remote_only] = page.entries.as_slice() else { panic!("two entries") };
        assert_eq!(bad_package.server.registry_id, "com.example/b@1.0.0");
        assert_eq!(bad_package.server.packages.len(), 1, "the bad package alone is dropped");
        assert_eq!(remote_only.server.registry_id, "com.example/c@2.0.0");
        assert!(remote_only.server.packages.is_empty(), "remote-only: no package");
        assert_eq!(remote_only.server.description.get(), "", "no description");
        assert_eq!(remote_only.title.get(), "", "no title");
    }

    #[test]
    fn replies_are_capped_before_and_after_parsing() {
        let vendors = AppVendors::builtin().unwrap();
        let page = |data: &[u8]| parse_page(data, "resolve", &vendors);
        let mut full = b"{\"servers\":[]}".to_vec();
        full.resize(MAX_REPLY_BYTES, b' ');
        assert!(page(&full).is_ok(), "at the cap");
        full.push(b' ');
        let len = MAX_REPLY_BYTES + 1;
        assert_eq!(page(&full), Err(RegistryReplyError::TooLarge { len }));
        assert!(matches!(page(b"{"), Err(RegistryReplyError::NotJson(_))));
        assert_eq!(page(b"{\"servers\":{}}"), Err(RegistryReplyError::NoServers));

        let mut long = entry("com.example/long", "1.0.0");
        long["server"]["description"] = json!("d".repeat(MAX_TEXT_CHARS * 2));
        long["server"]["title"] = json!("é".repeat(MAX_TEXT_CHARS * 2));
        let package = long["server"]["packages"][0].clone();
        long["server"]["packages"] = json!(vec![package; MAX_PACKAGES + 1]);
        let page = parse(&json!({ "servers": [long] }));
        let long = &page.entries[0];
        assert_eq!(long.server.description.get().chars().count(), MAX_TEXT_CHARS);
        assert_eq!(long.title.get().chars().count(), MAX_TEXT_CHARS);
        assert_eq!(long.server.packages.len(), MAX_PACKAGES);
    }

    #[test]
    fn the_cursor_of_the_next_page_is_read_when_there_is_one() {
        for (metadata, cursor) in [
            (
                json!({ "nextCursor": "com.example/a:1.0.0", "count": 100 }),
                Some("com.example/a:1.0.0"),
            ),
            (json!({ "nextCursor": "" }), None),
            (json!({ "nextCursor": null }), None),
            (json!({ "nextCursor": 7 }), None),
            (json!({ "count": 12 }), None),
            (json!(null), None),
        ] {
            let page = parse(&json!({ "servers": [], "metadata": metadata }));
            assert_eq!(page.cursor.as_deref(), cursor, "{metadata}");
        }
    }

    #[test]
    fn an_address_takes_only_an_app_key_and_a_cursor_that_stays_in_its_place() {
        let url = |app, cursor| PageUrl::new(app, cursor).map(|url| url.as_str().to_owned());
        assert_eq!(url("resolve", None).as_deref(), Some(FIRST_PAGE));
        let long = "x".repeat(65);
        for bad in ["", "ab", "Resolve", "resolve&limit=1000", "a b", "resolve\n", &long] {
            assert_eq!(url(bad, None), None, "{bad:?}");
        }
        for (cursor, encoded) in [
            ("com.example/a_b~c:1.0.0-rc.1+7", "com.example%2Fa_b~c%3A1.0.0-rc.1%2B7"),
            ("x&search=other#", "x%26search%3Dother%23"),
            ("a b\r\n\"é", "a%20b%0D%0A%22%C3%A9"),
        ] {
            let expected = format!("{FIRST_PAGE}&cursor={encoded}");
            assert_eq!(url("resolve", Some(cursor)), Some(expected), "{cursor:?}");
        }
        let longest = format!("{}:{}", "n".repeat(200), "\u{10ffff}".repeat(255));
        assert!(url("resolve", Some(&longest)).is_some(), "the longest the registry should give");
        let longest = "x".repeat(MAX_CURSOR_BYTES);
        assert!(url("resolve", Some(&longest)).is_some());
        assert_eq!(url("resolve", Some(&format!("{longest}x"))), None);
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
