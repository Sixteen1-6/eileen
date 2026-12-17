//! Darwin's memory counters and process status. The guard links only the system library.

use std::ffi::{CStr, c_char, c_void};
use std::io;
use std::mem::size_of_val;

use crate::memory::MacPages;

// From mach/mach_init.h, mach/mach_host.h, mach/mach_port.h, sys/sysctl.h and libproc.h.
// Mach port names and counts are 32-bit even on a 64-bit host.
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
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
}

/// Read an exact-size sysctl. Both hardware sizes and the byte counts at the start of
/// `xsw_usage` are native 64-bit words.
pub(crate) fn sysctl<const N: usize>(name: &CStr) -> io::Result<[u64; N]> {
    let mut words = [0; N];
    let mut len = size_of_val(&words);
    // SAFETY: name is NUL-terminated, words is writable for len bytes, len is a separate
    // writable size_t and a null new value with length zero requests only a read.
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
        return Err(io::Error::last_os_error());
    }
    if len != size_of_val(&words) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("wrong size for {name:?}")));
    }
    Ok(words)
}

/// Revision 1 of `vm_statistics64` in `mach/vm_statistics.h`. `HOST_VM_INFO64_REV1_COUNT`
/// ends just before revision 2's `swapped_count`, the current swap occupancy.
#[repr(C)]
#[derive(Default)]
struct VmStatistics64 {
    free: u32,
    active: u32,
    inactive: u32,
    wired: u32,
    zero_fill: u64,
    reactivations: u64,
    pageins: u64,
    pageouts: u64,
    faults: u64,
    cow_faults: u64,
    lookups: u64,
    hits: u64,
    purges: u64,
    purgeable: u32,
    speculative: u32,
    decompressions: u64,
    compressions: u64,
    swapins: u64,
    swapouts: u64,
    compressor_page_count: u32,
    throttled_count: u32,
    external_page_count: u32,
    internal_page_count: u32,
    total_uncompressed_pages_in_compressor: u64,
}

impl VmStatistics64 {
    const fn pages(&self) -> MacPages {
        MacPages {
            free: self.free,
            purgeable: self.purgeable,
            speculative: self.speculative,
            external: self.external_page_count,
            swapins: self.swapins,
        }
    }
}

pub(crate) fn vm_pages() -> io::Result<MacPages> {
    const HOST_VM_INFO64: i32 = 4;
    let mut vm = VmStatistics64::default();
    let words = u32::try_from(size_of_val(&vm) / size_of::<i32>()).map_err(io::Error::other)?;
    let mut count = words;
    // SAFETY: mach_host_self takes no arguments and returns a send right for this task.
    let host = unsafe { mach_host_self() };
    // SAFETY: host is live and the C-layout buffer has room for count integer_t words.
    // The separate in/out count stays writable throughout the call.
    let result =
        unsafe { host_statistics64(host, HOST_VM_INFO64, (&raw mut vm).cast(), &raw mut count) };
    // SAFETY: libSystem initialises this task's port name before running application code.
    let task = unsafe { mach_task_self_ };
    // SAFETY: this task owns one reference from mach_host_self, released exactly once even
    // when the statistics call fails.
    let released = unsafe { mach_port_deallocate(task, host) };
    if result != 0 || count != words {
        return Err(io::Error::other(format!(
            "host_statistics64 returned {result}, {count} words"
        )));
    }
    if released != 0 {
        return Err(io::Error::other(format!("mach_port_deallocate returned {released}")));
    }
    Ok(vm.pages())
}

/// The process id and state from `sys/proc_info.h`'s `proc_bsdshortinfo`.
#[repr(C)]
#[derive(Default)]
struct ShortInfo {
    pid: u32,
    parent: u32,
    group: u32,
    status: u32,
    command: [u8; 16],
    flags_and_ids: [u32; 8],
}

/// A zombie still has a PID, so an existence check alone would report a dead holder as live.
pub(crate) fn process_alive(pid: u32) -> bool {
    const PROC_PIDT_SHORTBSDINFO: i32 = 13;
    const SZOMB: u32 = 5;
    let Ok(id @ 1..) = i32::try_from(pid) else {
        return false;
    };
    let mut info = ShortInfo::default();
    let Ok(size) = i32::try_from(size_of_val(&info)) else {
        return false;
    };
    // SAFETY: id is a positive pid_t. This flavor takes a zero argument and writes at most
    // size bytes to the C-layout proc_bsdshortinfo owned by this frame.
    let read = unsafe { proc_pidinfo(id, PROC_PIDT_SHORTBSDINFO, 0, (&raw mut info).cast(), size) };
    read == size && info.pid == pid && info.status != SZOMB
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;
    use std::time::Duration;

    use super::VmStatistics64;

    #[test]
    fn macos_reads_revision_one_input_counters_and_excludes_inactive_anonymous_pages() {
        assert_eq!(size_of::<VmStatistics64>(), 38 * size_of::<i32>(), "revision 1 words");
        assert_eq!(offset_of!(VmStatistics64, pageins), 32, "pageins byte offset");
        assert_eq!(offset_of!(VmStatistics64, swapins), 112, "swapins byte offset");
        assert_eq!(offset_of!(VmStatistics64, external_page_count), 136, "file-backed offset");

        let mut vm = VmStatistics64 {
            free: 64,
            inactive: 1_024,
            purgeable: 64,
            external_page_count: 128,
            pageins: 50,
            pageouts: 100,
            swapins: 300,
            ..VmStatistics64::default()
        };
        let previous = vm.pages();
        vm.swapins += 2_000;
        let s = vm
            .pages()
            .sample(&previous, Duration::from_secs(5), 16_384, 8 << 30, Ok([0; 4]))
            .unwrap();
        assert_eq!(s.paging_kb_s, 6_400, "only swapins changed");
        assert_eq!(s.avail_mb, 4, "only purgeable and file-backed pages add to free");
    }

    /// #254: on the owner's Mac a build's own file reads moved `pageins` by 6 to 90 MB/s with
    /// memory to spare, and the guard refused every slot. Those reads are not paging.
    #[test]
    fn file_page_ins_alone_are_not_paging() {
        let mut vm = VmStatistics64 { free: 131_072, ..VmStatistics64::default() };
        let previous = vm.pages();
        // 90 MB/s of 16 KiB pages for five seconds.
        vm.pageins += 90 * 64 * 5;
        let s = vm
            .pages()
            .sample(&previous, Duration::from_secs(5), 16_384, 64 << 30, Ok([0; 4]))
            .unwrap();
        assert_eq!(s.paging_kb_s, 0, "file page-ins are left out of the paging rate");
    }
}
