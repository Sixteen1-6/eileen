//! `routes_lookup`'s neutral half (BUILD.md section 2.5, "Route discovery"): the registry query
//! for an app, the parser of the registry's reply, the namespaces it verifies, and
//! `app-vendors.toml`, which alone decides whether an entry comes from the app's maker.
//!
//! The word "official" is never derived here: an entry's publisher is its verified namespace,
//! shown as "GitHub user someone" or as the domain, and `from_app_vendor` holds only for a domain
//! namespace listed for that app, or one under it; never for `io.github.<user>`, and never from
//! the registry's `_meta` block, of which only `status` is read (since the 2025-12-11 schema it
//! is the only place an entry's status appears). The query asks for `version=latest`, so
//! `isLatest` is never needed.
//!
//! The registry's search matches any part of a server's name and sorts what it finds by name, so
//! most of what it has for `resolve` are "resolvers". A lookup reads page after page, keeps the
//! entries that name the app, at most 30 and at most 5 from one publisher, and puts the best first
//! ([`Search`]). The worker judges them, and Eileen vouches for none. A page over 256 KB is refused
//! before parsing, one malformed entry drops alone, and each text field is cut to 300 characters.
//!
//! Each page is asked for by the OS's own curl through the supervisor, with fixed arguments and
//! 10 s for the whole lookup ([`PageQuery`]), and each app's lookup is kept for a day
//! ([`LookupCache`]). Starting the child belongs to the tool handler, and matching a route
//! proposal to its job's lookup to the dispatcher.

pub mod cache;
pub mod namespace;
pub mod query;
pub mod registry;
pub mod search;
pub mod vendors;

pub use cache::LookupCache;
pub use namespace::{Namespace, split_name};
pub use query::{PageQuery, QueryFailure};
pub use registry::{PageUrl, RegistryReplyError};
pub use search::{Lookup, Search};
pub use vendors::{AppVendors, Vendor, VendorsError};
