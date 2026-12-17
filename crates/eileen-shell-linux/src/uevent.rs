//! [`Uevent`]: a kernel uevent as the `NETLINK_KOBJECT_UEVENT` socket carries it, the header
//! `action@devpath` and a NUL, then `KEY=VALUE` fields each ended by a NUL, as the kernel's
//! `kobject_uevent_env` writes them (`lib/kobject_uevent.c`). The display half of
//! `MachineProbe::watch` takes a message only from the kernel, but the parser trusts nothing in
//! it: it reads at most [`MAX_MESSAGE`] bytes, never panics, and the `linux_uevent` fuzz target
//! holds it to its invariants (`fuzz_entry`).

/// The longest message read. The kernel sends its environment, at most 2048 bytes
/// (`UEVENT_BUFFER_SIZE`), after a header of the action and the device path, which the
/// environment repeats; udev reads a message into 8 KiB, as here.
pub(crate) const MAX_MESSAGE: usize = 8192;

/// One uevent: its header's action and device path, and its fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Uevent<'a> {
    /// What happened, before the header's `@`: `add`, `remove`, `change`, `bind` and the like.
    pub(crate) action: &'a [u8],
    /// The device's path under `/sys`, after the `@`, from `/`.
    pub(crate) devpath: &'a [u8],
    /// The `KEY=VALUE` fields after the header's NUL, each ended by a NUL.
    fields: &'a [u8],
}

impl<'a> Uevent<'a> {
    /// Reads `message`: `None` when it is longer than [`MAX_MESSAGE`] or holds no NUL, or when
    /// its header is not an action, an `@` and a path from `/`, which leaves out the messages
    /// udev's daemon sends its own listeners (`libudev` and a binary header).
    pub(crate) fn parse(message: &'a [u8]) -> Option<Self> {
        if message.len() > MAX_MESSAGE {
            return None;
        }
        let mut parts = message.splitn(2, |&byte| byte == 0);
        let (header, fields) = (parts.next()?, parts.next()?);
        let mut halves = header.splitn(2, |&byte| byte == b'@');
        let (action, devpath) = (halves.next()?, halves.next()?);
        (!action.is_empty() && devpath.first() == Some(&b'/')).then_some(Self {
            action,
            devpath,
            fields,
        })
    }

    /// Its fields as (key, value), in order: each `KEY=VALUE` with a key, split at its first
    /// `=`. A field with no `=` or no key is passed over.
    pub(crate) fn fields(&self) -> impl Iterator<Item = (&'a [u8], &'a [u8])> + use<'a> {
        self.fields.split(|&byte| byte == 0).filter_map(|field| {
            let mut parts = field.splitn(2, |&byte| byte == b'=');
            let (key, value) = (parts.next()?, parts.next()?);
            (!key.is_empty()).then_some((key, value))
        })
    }

    /// The value of its first field named `key`.
    pub(crate) fn get(&self, key: &[u8]) -> Option<&'a [u8]> {
        self.fields().find(|(name, _)| *name == key).map(|(_, value)| value)
    }

    /// Whether it concerns a DRM device, a card or a connector: its `SUBSYSTEM` is `drm`.
    pub(crate) fn is_drm(&self) -> bool {
        self.get(b"SUBSYSTEM") == Some(b"drm")
    }
}

/// A uevent written as the kernel writes one: `action@devpath`, a NUL, and each field as
/// `KEY=VALUE` and a NUL. For the tests and the fuzz entry, which read messages back.
pub(crate) fn write_uevent(action: &[u8], devpath: &[u8], fields: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut message = [action, &b"@"[..], devpath, &b"\0"[..]].concat();
    for &(key, value) in fields {
        message.extend_from_slice(key);
        message.push(b'=');
        message.extend_from_slice(value);
        message.push(0);
    }
    message
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{MAX_MESSAGE, Uevent, write_uevent};

    /// A drm hotplug as i915 sends it on Ubuntu 24.04, from `udevadm monitor --kernel --property`.
    const HOTPLUG: &[u8] = b"change@/devices/pci0000:00/0000:00:02.0/drm/card1\0ACTION=change\0\
        DEVPATH=/devices/pci0000:00/0000:00:02.0/drm/card1\0SUBSYSTEM=drm\0HOTPLUG=1\0\
        CONNECTOR=236\0DEVNAME=dri/card1\0DEVTYPE=drm_minor\0SEQNUM=5122\0MAJOR=226\0MINOR=1\0";

    #[test]
    fn a_drm_hotplug_reads_with_its_header_and_fields() {
        let event = Uevent::parse(HOTPLUG).unwrap();
        assert_eq!(event.action, b"change", "the action");
        assert_eq!(event.devpath, b"/devices/pci0000:00/0000:00:02.0/drm/card1", "the path");
        assert_eq!(event.get(b"HOTPLUG"), Some(&b"1"[..]), "a field");
        assert_eq!(event.fields().count(), 10, "the trailing NUL ends the last field");
        assert!(event.is_drm(), "SUBSYSTEM=drm");
    }

    #[test]
    fn what_is_no_uevent_is_refused() {
        let refused: [(&[u8], &str); 7] = [
            (b"", "empty"),
            (b"change@/devices/x", "no NUL after the header"),
            (b"change /devices/x\0SUBSYSTEM=drm\0", "no @"),
            (b"@/devices/x\0SUBSYSTEM=drm\0", "no action"),
            (b"change@devices/x\0SUBSYSTEM=drm\0", "a relative path"),
            (b"change@\0SUBSYSTEM=drm\0", "no path"),
            (b"libudev\0\xfe\xed\xca\xfeSUBSYSTEM=drm\0", "udev's own header"),
        ];
        for (message, why) in refused {
            assert_eq!(Uevent::parse(message), None, "{why}");
        }
    }

    #[test]
    fn fields_without_a_key_or_an_equals_sign_are_passed_over_and_the_first_name_wins() {
        let message = b"add@/devices/x\0=drm\0SUBSYSTEM\0SUBSYSTEM=usb\0SUBSYSTEM=drm\0NAME=a=b";
        let event = Uevent::parse(message).unwrap();
        let fields: Vec<_> = event.fields().collect();
        let expected: [(&[u8], &[u8]); 3] =
            [(b"SUBSYSTEM", b"usb"), (b"SUBSYSTEM", b"drm"), (b"NAME", b"a=b")];
        assert_eq!(fields, expected, "the fields with a key and a value, unended last included");
        assert!(!event.is_drm(), "the first SUBSYSTEM is usb");
    }

    #[test]
    fn a_message_longer_than_the_kernel_sends_is_refused() {
        let filler = vec![b'x'; MAX_MESSAGE];
        let fields: [(&[u8], &[u8]); 2] = [(b"SUBSYSTEM", b"drm"), (b"F", &filler)];
        let long = write_uevent(b"change", b"/devices/x", &fields);
        assert_eq!(Uevent::parse(&long), None, "over the bound");
        let fits = &long[..MAX_MESSAGE];
        assert!(Uevent::parse(fits).is_some(), "the same bytes cut to the bound read");
    }

    /// A field as the kernel writes one: a key of capitals, digits and `_`, and a value with no
    /// NUL.
    fn field() -> impl Strategy<Value = (Vec<u8>, Vec<u8>)> {
        let key = proptest::collection::vec(prop::sample::select(b"ABCZ_09".to_vec()), 1..12);
        let value = proptest::collection::vec(1_u8..=255, 0..40);
        (key, value)
    }

    proptest! {
        #[test]
        fn a_uevent_written_as_the_kernel_writes_it_reads_back(
            action in "[a-z]{1,8}",
            path in proptest::collection::vec(1_u8..=255, 0..60),
            fields in proptest::collection::vec(field(), 0..12),
        ) {
            let devpath = [&b"/"[..], &path].concat();
            let pairs: Vec<(&[u8], &[u8])> =
                fields.iter().map(|(key, value)| (&key[..], &value[..])).collect();
            let message = write_uevent(action.as_bytes(), &devpath, &pairs);
            let event = Uevent::parse(&message).unwrap();
            prop_assert_eq!(event.action, action.as_bytes());
            prop_assert_eq!(event.devpath, &devpath[..]);
            prop_assert_eq!(event.fields().collect::<Vec<_>>(), pairs.clone());
            for (key, value) in &pairs {
                let first = pairs.iter().find(|(name, _)| name == key).map(|(_, value)| *value);
                prop_assert_eq!(event.get(key), first, "{:?} is {:?}", key, value);
            }
        }

        #[test]
        fn a_message_near_a_uevent_reads_as_the_format_says_and_as_parts_of_itself(
            message in near_or_not(),
        ) {
            let parsed = Uevent::parse(&message);
            prop_assert_eq!(parsed.is_some(), is_uevent(&message), "read when the format holds");
            if let Some(event) = parsed {
                let header = [event.action, &b"@"[..], event.devpath, &b"\0"[..]].concat();
                prop_assert!(message.starts_with(&header), "the header is the message's");
                prop_assert!(!event.action.contains(&b'@'), "the action ends at the first @");
                let mut fields = 0;
                for (key, value) in event.fields() {
                    prop_assert!(!key.is_empty() && !key.contains(&b'='), "a key, without =");
                    prop_assert!(!key.contains(&0) && !value.contains(&0), "no NUL in a field");
                    fields += 1;
                }
                let with_key = |field: &&[u8]| field.iter().position(|&b| b == b'=') > Some(0);
                let fields_after = &message[header.len()..];
                let keyed = fields_after.split(|&byte| byte == 0).filter(with_key).count();
                prop_assert_eq!(fields, keyed, "every field with a key and an =, and no other");
            }
        }
    }

    /// The bytes a uevent's syntax turns on, NUL, `=`, `@` and `/`, often, and a few others.
    const SYNTAX: &[u8] = b"\0\0\0===@@//aZ_\xff";

    /// A uevent as the kernel writes one, from the round trip's strategies.
    fn well_formed() -> impl Strategy<Value = Vec<u8>> {
        let action = proptest::collection::vec(prop::sample::select(b"acdeghn".to_vec()), 1..8);
        let path = proptest::collection::vec(1_u8..=255, 0..60);
        (action, path, proptest::collection::vec(field(), 0..8)).prop_map(
            |(action, path, fields)| {
                let devpath = [&b"/"[..], &path].concat();
                let pairs: Vec<(&[u8], &[u8])> =
                    fields.iter().map(|(key, value)| (&key[..], &value[..])).collect();
                write_uevent(&action, &devpath, &pairs)
            },
        )
    }

    /// One change to a message: a byte of [`SYNTAX`] written over one, put before one, or one
    /// taken out. Half of them fall within the header's first bytes, where the format turns.
    fn edit() -> impl Strategy<Value = (bool, prop::sample::Index, u8, prop::sample::Index)> {
        (any::<bool>(), any::<prop::sample::Index>(), 0_u8..3, any::<prop::sample::Index>())
    }

    /// A uevent with up to four edits made to it: some read, some do not.
    fn near_uevent() -> impl Strategy<Value = Vec<u8>> {
        (well_formed(), proptest::collection::vec(edit(), 0..5)).prop_map(|(mut message, edits)| {
            for (in_header, at, kind, byte) in edits {
                let within = if in_header { message.len().min(12) } else { message.len() };
                let at = at.index(within + 1);
                let byte = *byte.get(SYNTAX);
                match kind {
                    0 if at < message.len() => message[at] = byte,
                    1 => message.insert(at, byte),
                    _ if at < message.len() => {
                        let _ignored = message.remove(at);
                    }
                    _ => message.push(byte),
                }
            }
            message
        })
    }

    /// Mostly messages near a uevent, and some bytes of any kind, which almost never read.
    fn near_or_not() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![3 => near_uevent(), 1 => proptest::collection::vec(any::<u8>(), 0..300)]
    }

    /// Whether `message` is a uevent by the format's words alone: within [`MAX_MESSAGE`], with
    /// a NUL, and before the first one an action, an `@` and a path from `/`.
    fn is_uevent(message: &[u8]) -> bool {
        let Some(nul) = message.iter().position(|&byte| byte == 0) else { return false };
        let header = &message[..nul];
        let Some(at) = header.iter().position(|&byte| byte == b'@') else { return false };
        message.len() <= MAX_MESSAGE && at > 0 && header.get(at + 1) == Some(&b'/')
    }

    /// The property test above reads both kinds often: of 1024 messages it draws, between a
    /// quarter and three quarters read.
    #[test]
    fn the_messages_drawn_near_a_uevent_read_often_and_fail_often() {
        use proptest::strategy::ValueTree as _;
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        let strategy = near_or_not();
        let read = (0..1024)
            .filter(|_| Uevent::parse(&strategy.new_tree(&mut runner).unwrap().current()).is_some())
            .count();
        assert!((256..=768).contains(&read), "{read} of 1024 read");
    }
}
