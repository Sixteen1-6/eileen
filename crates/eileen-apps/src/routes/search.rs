//! One lookup, page by page and without IO (BUILD.md section 2.5).
//!
//! The registry finds a server when any part of its whole name holds the search term, sorts what
//! it finds by name and gives at most 100 a page. So `resolve` finds every "resolver", and `word`
//! every "keyword" and "password": on 2026-12-24, 6 of the 60 servers found for `resolve` said
//! they drive `DaVinci` Resolve, 4 of them past the first 30, and of the 212 for `word`, none of
//! the 5 that named Microsoft Word was among the first 30. A [`Search`] therefore reads up to
//! [`MAX_PAGES`] pages, keeps only the entries that name the app, and gives the best first.
//!
//! Anyone can publish there, so an entry's place is no vouch for it, and no publisher gets more
//! than [`MAX_PER_PUBLISHER`] places.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::tools::worker::{RegistryServer, RoutesLookupOutput};

use super::namespace::split_name;
use super::registry::{Listed, PageUrl, RegistryReplyError, parse_page};
use super::vendors::AppVendors;
use crate::install::plan_install;

/// The most pages one lookup reads: 1,000 servers. On 2026-12-24 the registry had 842 for `mail`
/// and 530 for `edge`, most of them about "email" and "knowledge". A term such as `git`, which is
/// in the name of everything a GitHub user publishes, has more.
pub const MAX_PAGES: usize = 10;
/// The most entries one lookup returns.
pub const MAX_SERVERS: usize = 30;
/// The most of them from one publisher, so that nobody can fill the list alone.
pub const MAX_PER_PUBLISHER: usize = 5;

/// What one lookup gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    /// The entries for the worker, the best first, at most [`MAX_SERVERS`].
    pub output: RoutesLookupOutput,
    /// How many entries were read and left out: malformed, a repeat, about something else, or
    /// past [`MAX_SERVERS`] or [`MAX_PER_PUBLISHER`].
    pub dropped: usize,
    /// Whether nothing cut it short: not a failed query, the deadline or a cursor too long to
    /// follow. One that stopped at [`MAX_PAGES`] is whole, since the next would stop there too.
    pub whole: bool,
}

/// How well an entry fits the app. The fields are compared in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[expect(clippy::struct_excessive_bools, reason = "four facts, each decided on its own")]
struct Fit {
    /// The app's maker published it.
    maker: bool,
    /// Its title or description names the app.
    described: bool,
    /// Eileen could install it: the registry has it as active, with an npm or `PyPI` package.
    installs: bool,
    /// Its own name, the part after the publisher's, has the app's key in it.
    named: bool,
}

/// The app a lookup is about.
#[derive(Debug, Clone)]
struct Wanted {
    /// The words of its app-index key.
    key: Vec<String>,
    /// The words of each name descriptions call it by.
    names: Vec<Vec<String>>,
}

impl Wanted {
    fn new(app: &str, vendors: &AppVendors) -> Self {
        let key = words(app);
        let names = vendors.vendor(app).map_or_else(
            || vec![key.clone()],
            |vendor| vendor.app_names().iter().map(|name| words(name)).collect(),
        );
        Self { key, names }
    }

    /// How `entry` fits the app, or `None` when neither its text nor its own name has the app in
    /// it. The search term is then part of another word, or of the publisher's name.
    fn fit(&self, entry: &Listed) -> Option<Fit> {
        let texts = [&entry.title, &entry.server.description].map(|text| words(text.get()));
        let says = |name: &Vec<String>| texts.iter().any(|text| has_phrase(text, name));
        let maker = entry.server.from_app_vendor;
        let own_name = split_name(entry.server.name.get()).map_or("", |(_, name)| name);
        let fit = Fit {
            maker,
            // Its maker may well call it by its key alone: Microsoft's "Word" is Microsoft Word.
            described: self.names.iter().any(says) || (maker && says(&self.key)),
            // Any plain folder will do: whether it installs does not depend on where.
            installs: plan_install(&entry.server, "mcp").is_ok(),
            named: has_phrase(&words(own_name), &self.key),
        };
        (fit.described || fit.named).then_some(fit)
    }
}

/// One lookup under way. The caller asks the registry for the page [`Search::next_page`] names,
/// hands the reply to [`Search::read_page`], and goes on until there is no next page, a query or
/// a reply fails, or its time is up.
#[derive(Debug, Clone)]
pub struct Search<'a> {
    app: &'a str,
    vendors: &'a AppVendors,
    wanted: Wanted,
    /// The page to ask for next.
    next: Option<PageUrl>,
    /// Whether a page is still to be read, also when its cursor is too long to ask for it.
    unread: bool,
    pages: usize,
    entries: usize,
    seen: BTreeSet<String>,
    found: Vec<(Fit, RegistryServer)>,
}

impl<'a> Search<'a> {
    /// A lookup of the app with this app-index key, or `None` for a key the registry cannot be
    /// asked for: it takes 3 characters or more, and Eileen sends only lowercase letters, digits
    /// and hyphens.
    #[must_use]
    pub fn new(app: &'a str, vendors: &'a AppVendors) -> Option<Self> {
        let first = PageUrl::new(app, None)?;
        Some(Self {
            app,
            vendors,
            wanted: Wanted::new(app, vendors),
            next: Some(first),
            unread: true,
            pages: 0,
            entries: 0,
            seen: BTreeSet::new(),
            found: Vec::new(),
        })
    }

    /// The page to ask for, or `None` when there is no other this lookup may read.
    #[must_use]
    pub const fn next_page(&self) -> Option<&PageUrl> {
        self.next.as_ref()
    }

    /// Reads the reply for the page [`Search::next_page`] named. A refused reply changes nothing.
    pub fn read_page(&mut self, reply: &[u8]) -> Result<(), RegistryReplyError> {
        let page = parse_page(reply, self.app, self.vendors)?;
        self.pages += 1;
        self.entries += page.entries.len() + page.malformed;
        for entry in page.entries {
            if self.seen.insert(entry.server.registry_id.clone())
                && let Some(fit) = self.wanted.fit(&entry)
            {
                self.found.push((fit, entry.server));
            }
        }
        let cursor = page.cursor.filter(|_| self.pages < MAX_PAGES);
        self.unread = cursor.is_some();
        self.next = cursor.and_then(|cursor| PageUrl::new(self.app, Some(&cursor)));
        Ok(())
    }

    /// What the pages read so far give, or `None` when none was read: then nothing is known, which
    /// is not the same as a registry that has no server for the app.
    #[must_use]
    pub fn finish(mut self) -> Option<Lookup> {
        // The sort is stable, so entries that fit equally well keep the registry's order.
        self.found.sort_by_key(|(fit, _)| Reverse(*fit));
        let mut places = BTreeMap::<String, usize>::new();
        let servers: Vec<_> = self
            .found
            .into_iter()
            .map(|(_, server)| server)
            .filter(|server| {
                let taken = places.entry(server.namespace.clone()).or_default();
                *taken += 1;
                *taken <= MAX_PER_PUBLISHER
            })
            .take(MAX_SERVERS)
            .collect();
        (self.pages > 0).then(|| Lookup {
            dropped: self.entries - servers.len(),
            output: RoutesLookupOutput { servers },
            whole: !self.unread,
        })
    }
}

/// The lowercase words of a text, split at anything but letters and digits.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether `words` holds `phrase`, its words next to each other and in order.
fn has_phrase(words: &[String], phrase: &[String]) -> bool {
    !phrase.is_empty() && words.windows(phrase.len()).any(|part| part == phrase)
}

#[cfg(test)]
mod tests;
