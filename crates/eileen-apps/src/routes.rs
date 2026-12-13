//! `routes_lookup`'s neutral half (BUILD.md section 2.5, "Route discovery"): the registry query
//! for an app, the parser of the registry's reply, the namespaces it verifies, and
//! `app-vendors.toml`, which alone decides whether an entry comes from the app's maker.
//!
//! The word "official" is never derived here: an entry's publisher is its verified namespace,
//! shown as "GitHub user someone" or as the domain, and `from_app_vendor` holds only for a domain
//! namespace listed for that app. Running the query (`curl.exe` through the supervisor) and the
//! day's cache come later.

pub mod namespace;
pub mod registry;
pub mod vendors;

pub use namespace::{Namespace, split_name};
pub use registry::{Lookup, RegistryReplyError, parse_reply, query_url};
pub use vendors::{AppVendors, Vendor, VendorsError};
