//! [`MacMachineIdentity`]: the platform UUID, for the fleet's machine hash (owner answer 6).

use std::time::Duration;

use eileen_platform::machine::normalise_os_id;
use eileen_platform::{MachineIdentity, PlatformError};

use crate::ffi;

/// The Mac's platform UUID (`IOPlatformUUID`), read through the kernel's `gethostuuid`, which
/// needs no `IOKit` link. On a physical Mac it is set at the factory; a virtual machine gets its
/// own. It answers the form `eileen_platform::machine::normalise_os_id` gives, 32 lower-case hex
/// digits, and only the neutral `machine_hash` combines it with the salt and the install id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacMachineIdentity {
    wait: Duration,
}

impl MacMachineIdentity {
    /// How long a read waits for `IOKit` to publish the UUID, which only matters early in boot.
    pub const WAIT: Duration = Duration::from_secs(1);

    /// The real machine, waiting at most [`Self::WAIT`].
    #[must_use]
    pub const fn system() -> Self {
        Self { wait: Self::WAIT }
    }
}

impl Default for MacMachineIdentity {
    fn default() -> Self {
        Self::system()
    }
}

impl MachineIdentity for MacMachineIdentity {
    /// The UUID, or `None` when it is all zeros. A UUID not published within the wait is
    /// `PlatformError::DeadlineExceeded`, never `None`, so a slow boot cannot change the hash.
    fn os_machine_id(&self) -> Result<Option<String>, PlatformError> {
        ffi::platform_uuid(self.wait).map(|uuid| id_from(&uuid))
    }
}

/// The UUID's bytes as `normalise_os_id` writes an id: the `IOKit` string without its hyphens,
/// in lower case. `None` for an all-zero UUID.
fn id_from(uuid: &[u8; 16]) -> Option<String> {
    // Each nibble is below 16, so `from_digit` always has an answer.
    let digit = |nibble: u8| char::from_digit(u32::from(nibble), 16).unwrap_or('0');
    let hex: String = uuid.iter().flat_map(|byte| [digit(byte >> 4), digit(byte & 0x0f)]).collect();
    normalise_os_id(&hex)
}

#[cfg(test)]
mod tests {
    use eileen_platform::MachineIdentity;
    use eileen_platform::machine::normalise_os_id;

    use super::{MacMachineIdentity, id_from};

    #[test]
    fn the_uuid_reads_as_the_ioreg_string_normalised() {
        // `ioreg -rd1 -c IOPlatformExpertDevice` shows the UUID as IOKit holds it, and the
        // kernel parses that string into these bytes.
        let shown = "0A1B2C3D-4E5F-6071-8293-A4B5C6D7E8F9";
        let bytes = [
            0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f, 0x60, 0x71, 0x82, 0x93, 0xa4, 0xb5, 0xc6, 0xd7,
            0xe8, 0xf9,
        ];
        assert_eq!(id_from(&bytes), normalise_os_id(shown), "the same id either way");
        assert_eq!(id_from(&bytes).as_deref(), Some("0a1b2c3d4e5f60718293a4b5c6d7e8f9"));
        assert_eq!(id_from(&[0; 16]), None, "an all-zero UUID is no id");
    }

    #[test]
    fn this_mac_has_one_id() {
        let identity = MacMachineIdentity::default();
        let id = identity.os_machine_id().unwrap().expect("a Mac has a platform UUID");
        assert_eq!(normalise_os_id(&id).as_deref(), Some(id.as_str()), "already normalised");
        assert_eq!(identity.os_machine_id().unwrap(), Some(id), "the same on every read");
    }
}
