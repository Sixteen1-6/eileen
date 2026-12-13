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
//! A reply over 256 KB is refused before parsing; one malformed entry drops alone, and a lookup
//! keeps at most 30 entries with each text field cut to 300 characters. The registry's search
//! matches any server name containing the term, so a lookup for `resolve` also lists servers
//! that have nothing to do with the app: the worker judges them, and Eileen vouches for none.
//!
//! The query runs as `curl.exe` through the supervisor with fixed arguments (no `.curlrc`, HTTPS
//! only, no redirect followed, a 10 s deadline and the 256 KB cap), and each app's lookup is kept
//! for a day, so a repeat lookup does not query the registry again. Starting the child belongs to
//! the tool handler, and matching a route proposal to its job's lookup to the dispatcher.

pub mod namespace;
pub mod query;
pub mod registry;
pub mod vendors;

pub use namespace::{Namespace, split_name};
pub use query::{LookupCache, QueryFailure, curl_args, curl_exe};
pub use registry::{Lookup, RegistryReplyError, parse_reply, query_url};
pub use vendors::{AppVendors, Vendor, VendorsError};
