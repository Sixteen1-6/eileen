//! The day's cache of lookups (BUILD.md section 2.5).
//!
//! One lookup per app is kept for a day, and never one that was cut short, so the next ask tries
//! again. A lookup is not used past its day even when the registry cannot be reached: a server
//! that turned out to be malware is deleted there, and a worker without a lookup drives the app
//! on screen instead. Matching a route proposal against the lookup its own job saw is the
//! dispatcher's (section 2.5, "A proposal must match the registry").

use std::collections::BTreeMap;

use eileen_contracts::ids::WallTime;

use super::search::Lookup;

/// How long a lookup stays cached, in microseconds: a day.
pub const CACHE_FOR_US: i64 = 86_400 * 1_000_000;
/// The most apps whose lookups are cached at once.
pub const MAX_CACHED_APPS: usize = 64;

/// One app's cached lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cached {
    fetched: WallTime,
    lookup: Lookup,
}

/// The day's cache of lookups, by app-index key. The day is the calendar's, since a monotonic
/// clock may stand still while a laptop sleeps.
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
    pub fn get(&self, app: &str, now: WallTime) -> Option<&Lookup> {
        self.apps.get(app).filter(|cached| fresh(cached.fetched, now)).map(|cached| &cached.lookup)
    }

    /// Keeps `lookup` for `app`, replacing an older one, unless it was cut short.
    /// Lookups older than a day go first; at [`MAX_CACHED_APPS`] the oldest makes room.
    pub fn put(&mut self, app: &str, lookup: Lookup, now: WallTime) {
        if !lookup.whole {
            return;
        }
        self.apps.retain(|kept, cached| kept != app && fresh(cached.fetched, now));
        if self.apps.len() >= MAX_CACHED_APPS {
            let oldest = self.apps.iter().min_by_key(|(_, cached)| cached.fetched);
            if let Some(oldest) = oldest.map(|(kept, _)| kept.clone()) {
                self.apps.remove(&oldest);
            }
        }
        self.apps.insert(app.to_owned(), Cached { fetched: now, lookup });
    }
}

/// Whether a lookup fetched at `fetched` is less than a day old at `now`. A clock set back to
/// before the fetch says nothing about its age, so it is not.
const fn fresh(fetched: WallTime, now: WallTime) -> bool {
    match now.0.checked_sub(fetched.0) {
        Some(age) => age >= 0 && age < CACHE_FOR_US,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::{Untrusted, WallTime};
    use eileen_contracts::tools::worker::{RegistryServer, RoutesLookupOutput};

    use super::{CACHE_FOR_US, Lookup, LookupCache, MAX_CACHED_APPS};

    /// A finished lookup that found one server with this registry id.
    fn found(id: &str) -> Lookup {
        let server = RegistryServer {
            registry_id: id.to_owned(),
            name: Untrusted::new(String::new()),
            namespace: String::new(),
            from_app_vendor: false,
            status: Untrusted::new(String::new()),
            description: Untrusted::new(String::new()),
            source_url: Untrusted::new(String::new()),
            packages: Vec::new(),
        };
        Lookup { output: RoutesLookupOutput { servers: vec![server] }, dropped: 0, whole: true }
    }

    #[test]
    fn a_lookup_is_kept_for_a_day_and_not_a_moment_longer() {
        let mut cache = LookupCache::new();
        cache.put("resolve", found("a/b@1"), WallTime(5));
        for age in [0, CACHE_FOR_US - 1] {
            assert_eq!(cache.get("resolve", WallTime(5 + age)), Some(&found("a/b@1")), "{age}");
        }
        assert_eq!(cache.get("resolve", WallTime(5 + CACHE_FOR_US)), None);
        assert_eq!(cache.get("premiere", WallTime(5)), None, "another app");
    }

    #[test]
    fn a_clock_set_back_makes_a_lookup_stale() {
        let mut cache = LookupCache::new();
        cache.put("resolve", found("a/b@1"), WallTime(1_000));
        assert_eq!(cache.get("resolve", WallTime(999)), None);
        assert_eq!(cache.get("resolve", WallTime(i64::MIN)), None);
        cache.put("premiere", found("a/b@2"), WallTime(0));
        assert_eq!(cache.get("resolve", WallTime(1_000)), None, "its age is not known, so it went");
    }

    #[test]
    fn a_lookup_cut_short_is_not_kept() {
        let mut cache = LookupCache::new();
        cache.put("resolve", Lookup { whole: false, ..found("a/b@1") }, WallTime(0));
        assert_eq!(cache.get("resolve", WallTime(0)), None);
    }

    #[test]
    fn a_newer_lookup_replaces_the_older_one_and_each_app_has_its_own() {
        let mut cache = LookupCache::new();
        cache.put("resolve", found("a/b@1"), WallTime(0));
        cache.put("premiere", found("a/c@1"), WallTime(5));
        cache.put("resolve", found("a/b@2"), WallTime(10));
        assert_eq!(cache.get("resolve", WallTime(10)), Some(&found("a/b@2")));
        assert_eq!(cache.get("premiere", WallTime(10)), Some(&found("a/c@1")));
        assert_eq!(cache.apps.len(), 2);
    }

    #[test]
    fn the_cache_holds_a_bounded_number_of_apps_and_drops_the_oldest() {
        let mut cache = LookupCache::new();
        // The names sort the other way round than the times do.
        for (time, i) in (0..MAX_CACHED_APPS).rev().enumerate() {
            cache.put(
                &format!("app-{i:02}"),
                found("a/b@1"),
                WallTime(i64::try_from(time).unwrap()),
            );
        }
        let now = WallTime(1_000);
        cache.put("one-more", found("a/b@1"), now);
        assert_eq!(cache.apps.len(), MAX_CACHED_APPS);
        let oldest = format!("app-{:02}", MAX_CACHED_APPS - 1);
        assert_eq!(cache.get(&oldest, now), None);
        for app in ["app-00", &format!("app-{:02}", MAX_CACHED_APPS - 2), "one-more"] {
            assert!(cache.get(app, now).is_some(), "{app}");
        }
        cache.put("one-more", found("a/b@2"), now);
        assert_eq!(cache.apps.len(), MAX_CACHED_APPS, "an app already there needs no more room");
        assert!(cache.get("app-00", now).is_some());
        assert!(cache.get(&format!("app-{:02}", MAX_CACHED_APPS - 2), now).is_some());
    }

    #[test]
    fn stale_lookups_go_when_a_new_one_arrives() {
        let mut cache = LookupCache::new();
        cache.put("resolve", found("a/b@1"), WallTime(0));
        cache.put("premiere", found("a/c@1"), WallTime(CACHE_FOR_US));
        assert_eq!(cache.apps.len(), 1);
    }
}
