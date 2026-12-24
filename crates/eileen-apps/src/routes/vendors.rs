//! `app-vendors.toml`, the only source of `from_app_vendor` (BUILD.md section 2.5): each
//! app-index key with its maker's name, the domain namespaces the maker publishes under and what
//! descriptions call the app.

use std::collections::BTreeMap;

use eileen_contracts::learn::PublisherKind;
use serde::Deserialize;

use super::namespace::Namespace;

/// The file this crate ships.
const BUILTIN: &str = include_str!("../../app-vendors.toml");

/// Why `app-vendors.toml` was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VendorsError {
    /// The file is not the expected TOML.
    #[error("app-vendors.toml does not parse: {0}")]
    Toml(String),
    /// A listed namespace is not a lowercase domain namespace.
    #[error(
        "app-vendors.toml lists `{namespace}` for `{app}`, which is not a lowercase domain namespace"
    )]
    NotDomain {
        /// The app.
        app: String,
        /// The namespace as written.
        namespace: String,
    },
    /// An app lists no namespace, no maker name or no name of its own.
    #[error("app-vendors.toml gives `{app}` no maker name, no namespace or no app name")]
    Incomplete {
        /// The app.
        app: String,
    },
}

/// One app's maker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vendor {
    name: String,
    app_names: Vec<String>,
    namespaces: Vec<Namespace>,
}

impl Vendor {
    /// The maker's name, as Eileen says it ("not by Blackmagic Design").
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What descriptions call the app ("`DaVinci` Resolve").
    #[must_use]
    pub fn app_names(&self) -> &[String] {
        &self.app_names
    }
}

/// The makers of the apps in Eileen's app index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppVendors {
    apps: BTreeMap<String, Vendor>,
}

/// One table of the file, as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VendorEntry {
    name: String,
    app_names: Vec<String>,
    namespaces: Vec<String>,
}

impl AppVendors {
    /// The `app-vendors.toml` this crate ships.
    pub fn builtin() -> Result<Self, VendorsError> {
        Self::from_toml(BUILTIN)
    }

    /// Reads a vendors file. Every namespace must already be in canonical form, lowercase, and
    /// a domain: a GitHub namespace never vouches for a maker.
    pub fn from_toml(text: &str) -> Result<Self, VendorsError> {
        let entries: BTreeMap<String, VendorEntry> =
            toml::from_str(text).map_err(|error| VendorsError::Toml(error.message().to_owned()))?;
        let mut apps = BTreeMap::new();
        for (app, entry) in entries {
            let app_named = entry.app_names.iter().all(|name| name.contains(char::is_alphanumeric));
            if entry.name.trim().is_empty()
                || entry.namespaces.is_empty()
                || entry.app_names.is_empty()
                || !app_named
            {
                return Err(VendorsError::Incomplete { app });
            }
            let mut namespaces = Vec::with_capacity(entry.namespaces.len());
            for written in entry.namespaces {
                match Namespace::parse(&written) {
                    Some(ns) if ns.kind() == PublisherKind::Domain && ns.as_str() == written => {
                        namespaces.push(ns);
                    }
                    _ => return Err(VendorsError::NotDomain { app, namespace: written }),
                }
            }
            let vendor = Vendor { name: entry.name, app_names: entry.app_names, namespaces };
            apps.insert(app, vendor);
        }
        Ok(Self { apps })
    }

    /// The maker of `app`, when the file lists one.
    #[must_use]
    pub fn vendor(&self, app: &str) -> Option<&Vendor> {
        self.apps.get(app)
    }

    /// Whether `namespace` is one of `app`'s maker's namespaces or lies under one. Always false
    /// for a GitHub namespace and for an app the file does not list.
    #[must_use]
    pub fn is_vendor(&self, app: &str, namespace: &Namespace) -> bool {
        namespace.kind() == PublisherKind::Domain
            && self
                .apps
                .get(app)
                .is_some_and(|vendor| vendor.namespaces.iter().any(|ns| namespace.is_within(ns)))
    }
}

#[cfg(test)]
mod tests {
    use super::{AppVendors, Namespace, VendorsError};

    fn ns(text: &str) -> Namespace {
        Namespace::parse(text).unwrap()
    }

    #[test]
    fn the_shipped_file_names_resolve_and_its_maker() {
        let vendors = AppVendors::builtin().unwrap();
        let resolve = vendors.vendor("resolve").unwrap();
        assert_eq!(
            (resolve.name(), resolve.app_names()),
            ("Blackmagic Design", ["DaVinci Resolve".to_owned()].as_slice())
        );
        assert!(vendors.is_vendor("resolve", &ns("com.blackmagicdesign")));
        assert!(vendors.is_vendor("photoshop", &ns("com.adobe.photoshop")), "a sub-namespace");
        assert!(!vendors.is_vendor("resolve", &ns("com.adobe")), "another app's maker");
        assert!(!vendors.is_vendor("resolve", &ns("io.github.blackmagicdesign")), "a GitHub user");
        assert!(!vendors.is_vendor("resolve", &ns("com.blackmagicdesignx")), "a lookalike");
        assert!(!vendors.is_vendor("notepad", &ns("com.microsoft")), "an unlisted app");
    }

    #[test]
    fn a_github_or_uncanonical_namespace_is_refused() {
        for (namespace, why) in [
            ("io.github.blackmagicdesign", "a GitHub namespace"),
            ("com.BlackmagicDesign", "not lowercase"),
            ("blackmagicdesign", "one label"),
        ] {
            let text = format!(
                "[resolve]\nname = \"B\"\napp_names = [\"R\"]\nnamespaces = [\"{namespace}\"]\n"
            );
            assert_eq!(
                AppVendors::from_toml(&text),
                Err(VendorsError::NotDomain {
                    app: "resolve".to_owned(),
                    namespace: namespace.to_owned()
                }),
                "{why}"
            );
        }
    }

    #[test]
    fn an_incomplete_or_unknown_table_is_refused() {
        let table = |name: &str, app_names: &str, namespaces: &str| {
            format!(
                "[resolve]\nname = \"{name}\"\napp_names = [{app_names}]\nnamespaces = [{namespaces}]\n"
            )
        };
        for text in [
            table("B", "\"R\"", ""),
            table(" ", "\"R\"", "\"com.b\""),
            table("B", "", "\"com.b\""),
            table("B", "\"R\", \" - \"", "\"com.b\""),
        ] {
            assert_eq!(
                AppVendors::from_toml(&text),
                Err(VendorsError::Incomplete { app: "resolve".to_owned() }),
                "{text}"
            );
        }
        let whole = table("B", "\"R\"", "\"com.b\"");
        assert!(AppVendors::from_toml(&whole).is_ok());
        let extra = format!("{whole}official = true\n");
        assert!(matches!(AppVendors::from_toml(&extra), Err(VendorsError::Toml(_))), "unknown key");
    }
}
