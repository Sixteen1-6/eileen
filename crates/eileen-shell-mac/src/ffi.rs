//! The Darwin calls the shell makes, all in libSystem: `sysctlbyname` for sizes and swap,
//! `host_statistics64` for the VM counters and `gethostuuid` for the platform UUID. Each becomes
//! a safe function that answers `PlatformError`.

use std::ffi::{CStr, c_char, c_void};
use std::io;
use std::mem::size_of_val;
use std::time::Duration;

use eileen_platform::PlatformError;

use crate::memory::Pages;

/// `errno`'s `EPERM` and `EACCES`: a sandbox may deny the swap query with either.
const DENIED: [i32; 2] = [1, 13];
/// `errno`'s `EWOULDBLOCK`: `gethostuuid` gave up waiting.
const EWOULDBLOCK: i32 = 35;

/// `struct timespec` on a 64-bit Darwin host: `time_t` and `long` are both 64-bit.
#[repr(C)]
struct Timespec {
    seconds: i64,
    nanoseconds: i64,
}

// From mach/mach_init.h, mach/mach_host.h, mach/mach_port.h, sys/sysctl.h and unistd.h. Mach
// port names and counts are 32-bit even on a 64-bit host.
unsafe extern "C" {
    fn mach_host_self() -> u32;
    static mach_task_self_: u32;
    fn mach_port_deallocate(task: u32, name: u32) -> i32;
    fn host_statistics64(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_len: *mut usize,
        new: *mut c_void,
        new_len: usize,
    ) -> i32;
    fn gethostuuid(id: *mut u8, wait: *const Timespec) -> i32;
}

/// The calling thread's `errno`, as `PlatformError::Os` for `call`.
fn os_error(call: &'static str) -> PlatformError {
    let code = io::Error::last_os_error().raw_os_error().unwrap_or(0);
    PlatformError::Os { call, code: i64::from(code) }
}

/// An exact-size sysctl of native 64-bit words: the hardware sizes, and the byte counts at the
/// start of `xsw_usage`. A wrong size is `PlatformError::Invalid`, never a partial value.
fn sysctl<const N: usize>(name: &'static CStr) -> Result<[u64; N], PlatformError> {
    let mut words = [0; N];
    let mut len = size_of_val(&words);
    // SAFETY: name is NUL-terminated, words is writable for len bytes, len is a separate
    // writable size_t, and a null new value with length zero asks only for a read.
    let result = unsafe {
        sysctlbyname(
            name.as_ptr(),
            words.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(os_error("sysctlbyname"));
    }
    if len != size_of_val(&words) {
        return Err(PlatformError::Invalid {
            what: "sysctl size",
            detail: format!("{name:?} gave {len} bytes"),
        });
    }
    Ok(words)
}

/// `hw.memsize`: physical memory, bytes.
pub(crate) fn physical_bytes() -> Result<u64, PlatformError> {
    sysctl::<1>(c"hw.memsize").map(|[bytes]| bytes)
}

/// `hw.pagesize`: the VM page size, bytes (16 KB on Apple silicon).
pub(crate) fn page_bytes() -> Result<u64, PlatformError> {
    sysctl::<1>(c"hw.pagesize").map(|[bytes]| bytes)
}

/// `vm.swapusage`'s available bytes, or `None` where a sandbox denies the query: headroom then
/// counts available memory alone, as the build guard does.
pub(crate) fn swap_free_bytes() -> Result<Option<u64>, PlatformError> {
    match sysctl::<4>(c"vm.swapusage") {
        // sys/sysctl.h's xsw_usage: total, available and used bytes, then the page size and the
        // encryption flag, which share the fourth word.
        Ok([_, available, _, _]) => Ok(Some(available)),
        Err(PlatformError::Os { code, .. }) if DENIED.iter().any(|d| i64::from(*d) == code) => {
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

/// Revision 1 of `vm_statistics64` in `mach/vm_statistics.h`, as the build guard reads it.
/// `HOST_VM_INFO64_REV1_COUNT` ends just before revision 2's `swapped_count`.
#[repr(C)]
#[derive(Default)]
pub(crate) struct VmStatistics64 {
    pub(crate) free: u32,
    pub(crate) active: u32,
    pub(crate) inactive: u32,
    pub(crate) wired: u32,
    pub(crate) zero_fill: u64,
    pub(crate) reactivations: u64,
    pub(crate) pageins: u64,
    pub(crate) pageouts: u64,
    pub(crate) faults: u64,
    pub(crate) cow_faults: u64,
    pub(crate) lookups: u64,
    pub(crate) hits: u64,
    pub(crate) purges: u64,
    pub(crate) purgeable: u32,
    pub(crate) speculative: u32,
    pub(crate) decompressions: u64,
    pub(crate) compressions: u64,
    pub(crate) swapins: u64,
    pub(crate) swapouts: u64,
    pub(crate) compressor_page_count: u32,
    pub(crate) throttled_count: u32,
    pub(crate) external_page_count: u32,
    pub(crate) internal_page_count: u32,
    pub(crate) total_uncompressed_pages_in_compressor: u64,
}

impl VmStatistics64 {
    /// The counters admission uses.
    pub(crate) const fn pages(&self) -> Pages {
        Pages {
            free: self.free,
            purgeable: self.purgeable,
            speculative: self.speculative,
            external: self.external_page_count,
            swapins: self.swapins,
        }
    }
}

/// The host's VM counters, `HOST_VM_INFO64` revision 1.
pub(crate) fn vm_pages() -> Result<Pages, PlatformError> {
    const HOST_VM_INFO64: i32 = 4;
    let mut vm = VmStatistics64::default();
    let words = u32::try_from(size_of_val(&vm) / size_of::<i32>())
        .map_err(|_| PlatformError::Invalid { what: "vm_statistics64", detail: "size".into() })?;
    let mut count = words;
    // SAFETY: mach_host_self takes no arguments and returns a send right for this task.
    let host = unsafe { mach_host_self() };
    // SAFETY: host is live, and the C-layout buffer has room for count integer_t words; the
    // separate in and out count stays writable throughout the call.
    let result =
        unsafe { host_statistics64(host, HOST_VM_INFO64, (&raw mut vm).cast(), &raw mut count) };
    // SAFETY: libSystem sets this task's port name before any application code runs.
    let task = unsafe { mach_task_self_ };
    // SAFETY: this task owns one reference from mach_host_self, released exactly once, even
    // when the statistics call failed.
    let released = unsafe { mach_port_deallocate(task, host) };
    if result != 0 {
        return Err(PlatformError::Os { call: "host_statistics64", code: i64::from(result) });
    }
    if count != words {
        return Err(PlatformError::Invalid {
            what: "vm_statistics64",
            detail: format!("{count} of {words} words"),
        });
    }
    if released != 0 {
        return Err(PlatformError::Os { call: "mach_port_deallocate", code: i64::from(released) });
    }
    Ok(vm.pages())
}

/// The platform UUID's 16 bytes, waiting at most `wait` for `IOKit` to publish it. The kernel's
/// `gethostuuid` reads `IOPlatformUUID` from the platform expert (xnu's `sys_generic.c` and
/// `IOBSDGetPlatformUUID`), the value `ioreg` shows. A zero wait would mean "for ever" to the
/// kernel, so a zero `wait` is raised to one millisecond.
pub(crate) fn platform_uuid(wait: Duration) -> Result<[u8; 16], PlatformError> {
    let wait = wait.max(Duration::from_millis(1));
    let timeout = Timespec {
        seconds: i64::try_from(wait.as_secs()).unwrap_or(i64::MAX),
        nanoseconds: i64::from(wait.subsec_nanos()),
    };
    let mut uuid = [0_u8; 16];
    // SAFETY: uuid is a writable uuid_t of 16 bytes owned by this frame, and timeout is a
    // valid timespec that outlives the call.
    let result = unsafe { gethostuuid(uuid.as_mut_ptr(), &raw const timeout) };
    if result == 0 {
        return Ok(uuid);
    }
    let error = os_error("gethostuuid");
    if matches!(error, PlatformError::Os { code, .. } if code == i64::from(EWOULDBLOCK)) {
        return Err(PlatformError::DeadlineExceeded { call: "gethostuuid" });
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;
    use std::time::Duration;

    use super::{VmStatistics64, page_bytes, physical_bytes, platform_uuid, swap_free_bytes};

    #[test]
    fn the_vm_counters_have_revision_ones_layout() {
        assert_eq!(size_of::<VmStatistics64>(), 38 * size_of::<i32>(), "revision 1 words");
        assert_eq!(offset_of!(VmStatistics64, pageins), 32, "pageins");
        assert_eq!(offset_of!(VmStatistics64, purgeable), 88, "purgeable");
        assert_eq!(offset_of!(VmStatistics64, speculative), 92, "speculative");
        assert_eq!(offset_of!(VmStatistics64, swapins), 112, "swapins");
        assert_eq!(offset_of!(VmStatistics64, external_page_count), 136, "file-backed pages");
    }

    #[test]
    fn file_page_ins_are_not_paging() {
        let mut vm = VmStatistics64 { swapins: 300, ..VmStatistics64::default() };
        let previous = vm.pages();
        vm.pageins += 1_000_000;
        assert_eq!(vm.pages().paged_in_since(&previous), 0, "file reads are not paging (#254)");
        vm.swapins += 5;
        assert_eq!(vm.pages().paged_in_since(&previous), 5, "swap-ins are");
    }

    #[test]
    fn this_mac_answers_every_query() {
        let physical = physical_bytes().unwrap();
        assert!(physical >= 1 << 30, "at least 1 GB of memory: {physical}");
        let page = page_bytes().unwrap();
        assert!(page == 4_096 || page == 16_384, "a 4 KB or 16 KB page: {page}");
        let pages = super::vm_pages().unwrap();
        assert!(u64::from(pages.free) * page <= physical, "free fits in memory");
        if let Some(swap) = swap_free_bytes().unwrap() {
            assert!(swap < 1 << 50, "a plausible swap figure: {swap}");
        }
        let first = platform_uuid(Duration::from_secs(1)).unwrap();
        assert_ne!(first, [0; 16], "a real UUID");
        assert_eq!(platform_uuid(Duration::ZERO).unwrap(), first, "the same each time");
    }
}
