//! The `SecretStore` suite (`tests/conformance/secret_store.rs`) on `FakeSecretStore` (`fake`).
//! Its Linux stage, on `LinuxSecretStore` over a fake Secret Service on the private bus, comes
//! with that store, which the draft #111 builds.

mod fake;

use super::verdict;

#[path = "../../conformance/secret_store.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;
