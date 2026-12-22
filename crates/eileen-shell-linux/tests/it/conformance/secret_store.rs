//! The `SecretStore` suite (`tests/conformance/secret_store.rs`) on `FakeSecretStore` (`fake`) and
//! on `LinuxSecretStore` through a bridge on the private bus, against the fake Secret Service of
//! the store's own tests (`linux`).

mod fake;
mod linux;

use eileen_trace::test_support::Captured;

use super::verdict;

#[path = "../../conformance/secret_store.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;

/// Each span and event `captured` holds, as one line of text with its name and all its fields.
fn lines(captured: &Captured) -> Vec<String> {
    let spans = captured.spans.iter().map(|span| format!("span {} {:?}", span.name, span.fields));
    let events = captured
        .events
        .iter()
        .map(|event| format!("{} {} {} {:?}", event.level, event.target, event.name, event.fields));
    spans.chain(events).collect()
}
