//! The page a browser window shows (BUILD.md sections 2.6 and 2.12, and WP5 acceptance 13): its
//! host, which decides the page's category ([`crate::categories`]) and what the URL rule holds
//! against it, and its whole address, which the ledger keeps. The backend has two readings of it
//! over UI Automation:
//!
//! - The address bar ([`bar_host`]) is part of the browser's own window, so reading it does not
//!   switch on the browser's accessibility for web pages. It gives the host and no more: a browser
//!   leaves the scheme, a `www.` or an escape out of what it shows, and the text does not say which.
//! - The page's own `Document` ([`loaded_page`]) has the address the browser loaded as its value,
//!   whole. Reading it switches that accessibility on, so it is for a window whose page is read
//!   anyway. A page can change the path, query and fragment there, never the host.
//!
//! A text counts only when it is written the way a browser writes the address of a loaded web
//! page: an `http` or `https` address, or in the bar one whose scheme is hidden, and a host in
//! lower case with an IPv4 address in four parts and no user name before it. Without a scheme a
//! bare word counts only as `localhost`, since it is a search otherwise. Anything else gives
//! nothing, which is the safe answer: the title then names the site, and the URL rule vouches for
//! no visited page while such a window is in sight.
//!
//! The bar does not always show the page. It keeps an edit the user left in it, Firefox shows the
//! words of a search on its results page, and Chromium hides the scheme of a file on a network
//! share (`server.example/report.html`). So the category reads the title as well when the host is on
//! no listed site, and a bar with keyboard focus gives nothing.

use std::net::{Ipv4Addr, Ipv6Addr};

use eileen_contracts::ids::Personal;

/// The longest host name, in characters.
pub(crate) const MAX_HOST: usize = 253;

/// The longest label of a host name, in characters.
const MAX_LABEL: usize = 63;

/// The longest address kept, in bytes. A longer one carries the state of a sign-in or a download,
/// which is of no use on another day.
const MAX_URL: usize = 2_048;

/// The address of the page a browser window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageAddress {
    /// The host, without the port.
    pub host: Personal<String>,
    /// The whole address, or `None` when it is too long to keep.
    pub url: Option<Personal<String>>,
}

/// The address of the page whose `Document` has this value, or `None` when it is no web page's.
#[must_use]
pub fn loaded_page(document_value: &str) -> Option<PageAddress> {
    let host = host_of(after_scheme(document_value)?)?;
    let kept =
        document_value.len() <= MAX_URL && document_value.chars().all(|c| c.is_ascii_graphic());
    let url = kept.then(|| Personal::new(document_value.to_owned()));
    Some(PageAddress { host: Personal::new(host), url })
}

/// The host of the page whose address a bar shows as `bar_text`, or `None` when the text is not
/// the address of a web page or may be the user's typing. `WindowInfo.url_host` holds it.
#[must_use]
pub fn bar_host(bar_text: &str, bar_focused: bool) -> Option<Personal<String>> {
    if bar_focused {
        return None;
    }
    let shown_whole = after_scheme(bar_text);
    let host = host_of(shown_whole.unwrap_or(bar_text))?;
    let named = shown_whole.is_some() || host.contains(['.', '[']) || host == "localhost";
    named.then(|| Personal::new(host))
}

/// What follows the scheme of a web page's address.
fn after_scheme(text: &str) -> Option<&str> {
    text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"))
}

/// The host of an address without its scheme, or `None` when no browser writes one that way.
fn host_of(rest: &str) -> Option<String> {
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => {
            port.parse().ok().filter(|number: &u16| number.to_string() == port)?;
            host
        }
        _ => authority,
    };
    if let Some(v6) = host.strip_prefix('[').and_then(|v6| v6.strip_suffix(']')) {
        let lower = !v6.contains(|c: char| c.is_ascii_uppercase());
        return (lower && v6.parse::<Ipv6Addr>().is_ok()).then(|| host.to_owned());
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    let label = |label: &str| {
        (1..=MAX_LABEL).contains(&label.len())
            && label.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_'))
    };
    // Only an IPv4 address ends in a label that starts with a digit.
    let last = host.rsplit('.').next()?;
    let numbers = last.starts_with(|c: char| c.is_ascii_digit());
    let valid = host.len() <= MAX_HOST
        && host.split('.').all(label)
        && (!numbers || host.parse::<Ipv4Addr>().is_ok());
    valid.then(|| host.to_owned())
}

#[cfg(test)]
mod tests;
