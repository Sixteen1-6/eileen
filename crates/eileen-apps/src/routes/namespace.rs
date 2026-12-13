//! Server names and the namespaces the registry verifies (BUILD.md section 2.5, "Who published
//! it"). The registry verifies only the part of a server name before the `/`: `io.github.<user>`
//! through that GitHub account, and a reverse-DNS namespace through DNS or HTTP proof for that
//! domain. Everything else in an entry is the publisher's own text.

use eileen_contracts::learn::{Publisher, PublisherKind};

/// The longest server name the registry accepts.
const MAX_NAME_LEN: usize = 200;
/// The longest GitHub login.
const MAX_GITHUB_USER_LEN: usize = 39;
/// The longest DNS label.
const MAX_LABEL_LEN: usize = 63;
/// The longest domain name.
const MAX_DOMAIN_LEN: usize = 253;
/// The prefix of a GitHub namespace, with its trailing dot.
const GITHUB_PREFIX: &str = "io.github.";

/// A verified namespace in canonical form: lowercase, since GitHub logins and domain names both
/// ignore case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespace {
    text: String,
    kind: PublisherKind,
    display: String,
}

impl Namespace {
    /// Reads a namespace, or `None` when it is neither `io.github.<user>` with a valid GitHub
    /// login nor a reverse-DNS domain of two or more valid labels. A longer `io.github.` name
    /// (`io.github.someone.tools`) is refused: no GitHub account verifies it.
    #[must_use]
    pub fn parse(namespace: &str) -> Option<Self> {
        let text = namespace.to_ascii_lowercase();
        if let Some(user) = text.strip_prefix(GITHUB_PREFIX) {
            return github_user_ok(user).then(|| Self {
                display: format!("GitHub user {user}"),
                kind: PublisherKind::GitHub,
                text: text.clone(),
            });
        }
        let labels: Vec<&str> = text.split('.').collect();
        let tld_ok = labels.first().is_some_and(|tld| !tld.bytes().all(|b| b.is_ascii_digit()));
        if text.len() > MAX_DOMAIN_LEN || labels.len() < 2 || !tld_ok {
            return None;
        }
        if !labels.iter().all(|label| label_ok(label)) {
            return None;
        }
        let display = labels.iter().rev().copied().collect::<Vec<_>>().join(".");
        Some(Self { text, kind: PublisherKind::Domain, display })
    }

    /// The namespace, lowercase.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// How the registry verified it.
    #[must_use]
    pub const fn kind(&self) -> PublisherKind {
        self.kind
    }

    /// What Eileen shows and says: "GitHub user someone" or "blackmagicdesign.com".
    #[must_use]
    pub fn display(&self) -> &str {
        &self.display
    }

    /// Whether this namespace is `parent` or lies under it on a label boundary
    /// (`com.adobe.photoshop` under `com.adobe`, never `com.adobex`). Only domain namespaces have
    /// children: the registry verifies a GitHub namespace exactly.
    #[must_use]
    pub fn is_within(&self, parent: &Self) -> bool {
        if self.kind != PublisherKind::Domain || parent.kind != PublisherKind::Domain {
            return self == parent;
        }
        self.text
            .strip_prefix(&parent.text)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    }

    /// The publisher record a route proposal carries.
    #[must_use]
    pub fn publisher(&self) -> Publisher {
        Publisher { namespace: self.text.clone(), kind: self.kind, display: self.display.clone() }
    }
}

/// Splits a server name into its namespace and the rest, or `None` when it breaks the
/// registry's own format: `<namespace>/<name>`, with ASCII letters, digits, `.` and `-` before
/// the one `/`, the same and `_` after it, and at most 200 characters.
#[must_use]
pub fn split_name(name: &str) -> Option<(&str, &str)> {
    let (namespace, rest) = name.split_once('/')?;
    let namespace_ok = !namespace.is_empty()
        && namespace.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let rest_ok = !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    (name.len() <= MAX_NAME_LEN && namespace_ok && rest_ok).then_some((namespace, rest))
}

/// A GitHub login: letters, digits and single hyphens, neither first nor last, at most 39.
fn github_user_ok(user: &str) -> bool {
    !user.is_empty()
        && user.len() <= MAX_GITHUB_USER_LEN
        && user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !user.starts_with('-')
        && !user.ends_with('-')
        && !user.contains("--")
}

/// A DNS label in lowercase: letters, digits and hyphens, neither first nor last, at most 63.
fn label_ok(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_LABEL_LEN
        && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-')
}

#[cfg(test)]
mod tests {
    use eileen_contracts::learn::PublisherKind;

    use super::{Namespace, split_name};

    #[test]
    fn github_namespaces_name_the_user() {
        let ns = Namespace::parse("io.github.Someone").unwrap();
        assert_eq!(ns.as_str(), "io.github.someone", "lowercase");
        assert_eq!(ns.kind(), PublisherKind::GitHub);
        assert_eq!(ns.display(), "GitHub user someone");
        for bad in ["io.github.", "io.github.-x", "io.github.x-", "io.github.a--b", "io.github.a.b"]
        {
            assert_eq!(Namespace::parse(bad), None, "{bad}");
        }
        assert_eq!(Namespace::parse(&format!("io.github.{}", "a".repeat(40))), None, "too long");
    }

    #[test]
    fn domain_namespaces_read_as_the_domain() {
        let ns = Namespace::parse("com.BlackmagicDesign").unwrap();
        assert_eq!(ns.as_str(), "com.blackmagicdesign");
        assert_eq!(ns.kind(), PublisherKind::Domain);
        assert_eq!(ns.display(), "blackmagicdesign.com");
        assert_eq!(
            Namespace::parse("com.adobe.photoshop").unwrap().display(),
            "photoshop.adobe.com"
        );
        assert_eq!(Namespace::parse("io.github").unwrap().display(), "github.io", "GitHub's own");
        for bad in
            ["com", "", "com..x", "com.-x", "com.x-", "123.example", "com.ex_ample", "com.\u{e9}"]
        {
            assert_eq!(Namespace::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn sub_namespaces_stop_at_label_boundaries() {
        let adobe = Namespace::parse("com.adobe").unwrap();
        assert!(Namespace::parse("com.adobe").unwrap().is_within(&adobe));
        assert!(Namespace::parse("com.adobe.photoshop").unwrap().is_within(&adobe));
        assert!(!Namespace::parse("com.adobex").unwrap().is_within(&adobe));
        assert!(!Namespace::parse("com").is_some_and(|ns| ns.is_within(&adobe)));
        let user = Namespace::parse("io.github.adobe").unwrap();
        assert!(!user.is_within(&adobe), "a GitHub user is never under a domain");
        assert!(user.is_within(&user));
    }

    #[test]
    fn server_names_follow_the_registry_format() {
        assert_eq!(
            split_name("io.github.someone/resolve-mcp"),
            Some(("io.github.someone", "resolve-mcp"))
        );
        assert_eq!(
            split_name("com.blackmagicdesign/resolve_mcp.v2"),
            Some(("com.blackmagicdesign", "resolve_mcp.v2"))
        );
        for bad in ["resolve", "/x", "x/", "a/b/c", "a b/c", "a/b c", "a_b/c", "a/b\n"] {
            assert_eq!(split_name(bad), None, "{bad:?}");
        }
        let long = format!("com.example/{}", "x".repeat(190));
        assert_eq!(split_name(&long), None, "over 200 characters");
    }
}
