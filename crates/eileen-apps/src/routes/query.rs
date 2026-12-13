//! Running the registry query and keeping its answers for a day (BUILD.md section 2.5): the
//! `curl.exe` arguments, what its exit code means, and the day's cache of lookups.
//!
//! The arguments are fixed but for the app key, which [`query_url`] has already checked. They
//! turn off the user's `.curlrc` (it could add an output file, headers or a different host), allow
//! HTTPS only, follow no redirect (there is no `--location`; a redirect's body reaches the parser
//! and is refused there as not JSON), and carry the deadline and the size cap, so curl stops on
//! its own;
//! the runner still reads at most one byte past [`MAX_REPLY_BYTES`] and kills the child at the
//! deadline. On Windows the runner starts curl by its full path under the system root
//! ([`curl_exe`]), never through `PATH`, where a planted `curl.exe` would win.
//!
//! The cache is sans-IO: the caller passes the monotonic time. It keeps one lookup per app for a
//! day, holds at most [`MAX_CACHED_APPS`] apps, and never keeps a failed query, so the next ask
//! tries again. It only spares the registry a repeat query: matching a route proposal against
//! the lookup its own job saw is the dispatcher's (section 2.5, "A proposal must match the
//! registry").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::registry::{Lookup, MAX_REPLY_BYTES, query_url};
use eileen_contracts::ids::MonoTime;

/// How long one query may run, in milliseconds; curl gets the same limit.
pub const QUERY_DEADLINE_MS: u64 = 10_000;
/// How long curl may spend connecting, in seconds.
const CONNECT_TIMEOUT_S: u64 = 5;
/// How long a lookup stays cached, in nanoseconds: a day.
pub const CACHE_FOR_NS: u64 = 86_400 * 1_000_000_000;
/// The most apps whose lookups are cached at once.
pub const MAX_CACHED_APPS: usize = 64;

/// curl's arguments for the registry query for `app`, or `None` for a key [`query_url`] refuses.
/// `--disable` must stay first: curl reads it only there.
#[must_use]
pub fn curl_args(app: &str) -> Option<Vec<String>> {
    let url = query_url(app)?;
    let fixed = [
        "--disable",
        "--silent",
        "--show-error",
        "--fail",
        "--globoff",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-redirs",
        "0",
        "--header",
        "Accept: application/json",
    ];
    let mut args: Vec<String> = fixed.iter().map(|arg| (*arg).to_owned()).collect();
    args.extend([
        "--connect-timeout".to_owned(),
        CONNECT_TIMEOUT_S.to_string(),
        "--max-time".to_owned(),
        (QUERY_DEADLINE_MS / 1000).to_string(),
        "--max-filesize".to_owned(),
        MAX_REPLY_BYTES.to_string(),
        "--url".to_owned(),
        url,
    ]);
    Some(args)
}

/// The `curl.exe` that ships with Windows, under `system_root` (`%SystemRoot%`).
#[must_use]
pub fn curl_exe(system_root: &Path) -> PathBuf {
    system_root.join("System32").join("curl.exe")
}

/// Why a query gave no reply to parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QueryFailure {
    /// The registry could not be reached: no name resolution, no connection or no proxy.
    #[error("the MCP registry could not be reached")]
    Unreachable,
    /// The query passed its deadline.
    #[error("the MCP registry did not answer within {} seconds", QUERY_DEADLINE_MS / 1000)]
    TimedOut,
    /// The reply passed the size cap.
    #[error("the MCP registry's reply was over the {MAX_REPLY_BYTES}-byte cap")]
    TooLarge,
    /// The registry answered with an HTTP error.
    #[error("the MCP registry answered with an error")]
    Refused,
    /// The TLS handshake or the certificate check failed.
    #[error("the connection to the MCP registry was not secure")]
    Insecure,
    /// curl failed for another reason.
    #[error("the registry query failed (curl exit code {0:?})")]
    Other(Option<i32>),
}

impl QueryFailure {
    /// What the end of a curl run means: `killed` when the runner killed it at its own deadline,
    /// which says nothing through the exit code (on Windows a killed job exits with code 1),
    /// else curl's exit code (`None` when a signal ended it). Exit code 0 is not a failure and
    /// gives `None`.
    #[must_use]
    pub const fn from_exit(code: Option<i32>, killed: bool) -> Option<Self> {
        if killed {
            return Some(Self::TimedOut);
        }
        let Some(code) = code else {
            return Some(Self::Other(None));
        };
        Some(match code {
            0 => return None,
            5..=7 => Self::Unreachable,
            28 => Self::TimedOut,
            63 => Self::TooLarge,
            22 => Self::Refused,
            35 | 51 | 53 | 54 | 58 | 59 | 60 | 66 | 77 | 80 | 83 | 90 | 91 => Self::Insecure,
            other => Self::Other(Some(other)),
        })
    }
}

/// One app's cached lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cached {
    fetched: MonoTime,
    lookup: Lookup,
}

/// The day's cache of lookups, by app-index key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LookupCache {
    apps: BTreeMap<String, Cached>,
}

impl LookupCache {
    /// An empty cache.
    #[must_use]
    pub const fn new() -> Self {
        Self { apps: BTreeMap::new() }
    }

    /// The cached lookup for `app`, while it is less than a day old.
    #[must_use]
    pub fn get(&self, app: &str, now: MonoTime) -> Option<&Lookup> {
        self.apps.get(app).filter(|cached| fresh(cached.fetched, now)).map(|cached| &cached.lookup)
    }

    /// Keeps `lookup` for `app`, replacing an older one. Stale lookups go first; at
    /// [`MAX_CACHED_APPS`] the oldest is dropped to make room.
    pub fn put(&mut self, app: &str, lookup: Lookup, now: MonoTime) {
        self.apps.retain(|_, cached| fresh(cached.fetched, now));
        if !self.apps.contains_key(app) && self.apps.len() >= MAX_CACHED_APPS {
            let oldest = self
                .apps
                .iter()
                .min_by_key(|(key, cached)| (cached.fetched, (*key).clone()))
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.apps.remove(&oldest);
            }
        }
        self.apps.insert(app.to_owned(), Cached { fetched: now, lookup });
    }

    /// How many apps have a lookup kept, fresh or not.
    #[must_use]
    pub fn len(&self) -> usize {
        self.apps.len()
    }

    /// Whether no lookup is kept.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
    }
}

/// Whether a lookup fetched at `fetched` is still fresh at `now`. A time before the fetch cannot
/// happen with a monotonic clock, so it counts as stale rather than as fresh forever.
const fn fresh(fetched: MonoTime, now: MonoTime) -> bool {
    match now.0.checked_sub(fetched.0) {
        Some(age) => age < CACHE_FOR_NS,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::{MonoTime, Untrusted};
    use eileen_contracts::tools::worker::{RegistryServer, RoutesLookupOutput};

    use super::{CACHE_FOR_NS, LookupCache, MAX_CACHED_APPS, QueryFailure, curl_args, curl_exe};
    use crate::routes::registry::{Lookup, MAX_REPLY_BYTES, query_url};

    fn lookup(ids: &[&str]) -> Lookup {
        let servers = ids
            .iter()
            .map(|id| RegistryServer {
                registry_id: (*id).to_owned(),
                name: Untrusted::new(id.split('@').next().unwrap_or_default().to_owned()),
                namespace: "io.github.someone".to_owned(),
                from_app_vendor: false,
                status: Untrusted::new("active".to_owned()),
                description: Untrusted::new(String::new()),
                source_url: Untrusted::new(String::new()),
                packages: Vec::new(),
            })
            .collect();
        Lookup { output: RoutesLookupOutput { servers }, dropped: 0 }
    }

    const fn at(ns: u64) -> MonoTime {
        MonoTime(ns)
    }

    #[test]
    fn the_arguments_turn_off_curlrc_first_and_carry_the_caps() {
        let args = curl_args("resolve").unwrap_or_default();
        assert_eq!(args.first().map(String::as_str), Some("--disable"));
        let after = |flag: &str| {
            args.iter().position(|arg| arg == flag).and_then(|i| args.get(i + 1)).cloned()
        };
        assert_eq!(after("--max-time").as_deref(), Some("10"));
        assert_eq!(after("--max-filesize"), Some(MAX_REPLY_BYTES.to_string()));
        assert_eq!(after("--proto").as_deref(), Some("=https"));
        assert_eq!(after("--proto-redir").as_deref(), Some("=https"));
        assert_eq!(after("--max-redirs").as_deref(), Some("0"));
        assert_eq!(after("--url"), query_url("resolve"));
        assert_eq!(args.last(), query_url("resolve").as_ref());
        assert!(args.iter().any(|arg| arg == "--fail"));
        assert!(!args.iter().any(|arg| arg == "--output" || arg == "-o" || arg == "--config"));
    }

    #[test]
    fn a_key_the_query_refuses_builds_no_command() {
        for app in ["", "Resolve", "resolve --output x", "a&b", "../x", "résolve"] {
            assert_eq!(curl_args(app), None, "{app:?}");
        }
    }

    #[test]
    fn curl_is_started_from_the_system_folder() {
        let path = curl_exe(std::path::Path::new("C:/Windows"));
        assert!(path.ends_with("System32/curl.exe"), "{path:?}");
        assert!(path.starts_with("C:/Windows"), "{path:?}");
    }

    #[test]
    fn curl_exit_codes_become_failures() {
        let exit = |code| QueryFailure::from_exit(Some(code), false);
        assert_eq!(exit(0), None);
        assert_eq!(exit(6), Some(QueryFailure::Unreachable));
        assert_eq!(exit(7), Some(QueryFailure::Unreachable));
        assert_eq!(exit(28), Some(QueryFailure::TimedOut));
        assert_eq!(exit(63), Some(QueryFailure::TooLarge));
        assert_eq!(exit(22), Some(QueryFailure::Refused));
        assert_eq!(exit(60), Some(QueryFailure::Insecure));
        assert_eq!(exit(35), Some(QueryFailure::Insecure));
        assert_eq!(exit(1), Some(QueryFailure::Other(Some(1))));
        assert_eq!(exit(56), Some(QueryFailure::Other(Some(56))));
        assert_eq!(QueryFailure::from_exit(None, false), Some(QueryFailure::Other(None)));
    }

    #[test]
    fn a_kill_at_the_deadline_is_a_timeout_whatever_the_exit_code() {
        for code in [Some(1), None, Some(0), Some(137)] {
            assert_eq!(
                QueryFailure::from_exit(code, true),
                Some(QueryFailure::TimedOut),
                "{code:?}"
            );
        }
    }

    #[test]
    fn a_lookup_is_kept_for_a_day_and_not_a_moment_longer() {
        let mut cache = LookupCache::new();
        cache.put("resolve", lookup(&["io.github.someone/resolve-mcp@1.0.0"]), at(5));
        assert!(cache.get("resolve", at(5)).is_some());
        assert!(cache.get("resolve", at(5 + CACHE_FOR_NS - 1)).is_some());
        assert_eq!(cache.get("resolve", at(5 + CACHE_FOR_NS)), None);
        assert_eq!(cache.get("premiere", at(5)), None);
    }

    #[test]
    fn a_time_before_the_fetch_counts_as_stale() {
        let mut cache = LookupCache::new();
        cache.put("resolve", lookup(&["a/b@1"]), at(1_000));
        assert_eq!(cache.get("resolve", at(999)), None);
    }

    #[test]
    fn a_newer_lookup_replaces_the_older_one() {
        let mut cache = LookupCache::new();
        cache.put("resolve", lookup(&["a/b@1"]), at(0));
        cache.put("resolve", lookup(&["a/b@2"]), at(10));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get("resolve", at(10)), Some(&lookup(&["a/b@2"])));
    }

    #[test]
    fn each_app_keeps_its_own_lookup() {
        let mut cache = LookupCache::new();
        cache.put("resolve", lookup(&["com.blackmagicdesign/resolve@21.1.0"]), at(0));
        cache.put("premiere", lookup(&["io.github.someone/premiere@0.1.0"]), at(0));
        assert_eq!(
            cache.get("resolve", at(1)),
            Some(&lookup(&["com.blackmagicdesign/resolve@21.1.0"]))
        );
        assert_eq!(
            cache.get("premiere", at(1)),
            Some(&lookup(&["io.github.someone/premiere@0.1.0"]))
        );
    }

    #[test]
    fn the_cache_holds_a_bounded_number_of_apps_and_drops_the_oldest() {
        let mut cache = LookupCache::new();
        for i in 0..MAX_CACHED_APPS {
            cache.put(&format!("app-{i}"), lookup(&[]), at(u64::try_from(i).unwrap_or(0) + 1));
        }
        assert_eq!(cache.len(), MAX_CACHED_APPS);
        cache.put("one-more", lookup(&[]), at(1_000));
        assert_eq!(cache.len(), MAX_CACHED_APPS);
        assert_eq!(cache.get("app-0", at(1_000)), None);
        assert!(cache.get("app-1", at(1_000)).is_some());
        assert!(cache.get("one-more", at(1_000)).is_some());
    }

    #[test]
    fn stale_lookups_are_dropped_when_a_new_one_arrives() {
        let mut cache = LookupCache::new();
        cache.put("resolve", lookup(&[]), at(0));
        cache.put("premiere", lookup(&[]), at(CACHE_FOR_NS + 1));
        assert_eq!(cache.len(), 1);
        assert!(cache.get("premiere", at(CACHE_FOR_NS + 1)).is_some());
    }
}
