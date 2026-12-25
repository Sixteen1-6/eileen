//! The Darwin calls the shell makes in libSystem: `sysctlbyname` for sizes, swap and the
//! processor, `host_statistics64` for the VM counters, `host_statistics` for the CPU ticks,
//! `statfs` for a volume, libproc for the process list, `gethostuuid` for the platform UUID and
//! `localtime_r` for the local time. Each becomes a safe function that answers `PlatformError`.
//! `local_auth` holds the calls of the one framework, `LocalAuthentication`.

mod local_auth;

use std::ffi::{CStr, CString, c_char, c_void};
use std::io;
use std::mem::size_of_val;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::time::Duration;

use eileen_platform::PlatformError;

pub(crate) use local_auth::{Context, has_screen};

use crate::memory::Pages;
use crate::probe::{CpuTicks, Volume};
use crate::processes::Process;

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

// From mach/mach_init.h, mach/mach_host.h, mach/mach_port.h, sys/sysctl.h, libproc.h, unistd.h
// and time.h. Mach port names and counts are 32-bit even on a 64-bit host.
unsafe extern "C" {
    fn mach_host_self() -> u32;
    static mach_task_self_: u32;
    fn mach_port_deallocate(task: u32, name: u32) -> i32;
    fn host_statistics64(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    fn host_statistics(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    fn statfs(path: *const c_char, buf: *mut StatFs) -> i32;
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_len: *mut usize,
        new: *mut c_void,
        new_len: usize,
    ) -> i32;
    fn gethostuuid(id: *mut u8, wait: *const Timespec) -> i32;
    fn proc_listallpids(buffer: *mut c_void, buffer_size: i32) -> i32;
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
    fn localtime_r(clock: *const i64, result: *mut LocalTm) -> *mut LocalTm;
}

/// `struct tm` in `_time.h`.
#[repr(C)]
struct LocalTm {
    /// Second, minute, hour, day, month, year, weekday, day of the year and whether daylight
    /// time is in force.
    fields: [i32; 9],
    /// `tm_gmtoff`: seconds east of UTC.
    utc_offset: i64,
    zone: *const c_char,
}

/// `struct statfs` in sys/mount.h with 64-bit inodes, the only layout on arm64 (where the
/// `statfs` symbol needs no `$INODE64` suffix).
#[repr(C)]
struct StatFs {
    block_size: u32,
    io_size: i32,
    blocks: u64,
    blocks_free: u64,
    blocks_available: u64,
    files: u64,
    files_free: u64,
    fsid: [i32; 2],
    owner: u32,
    fs_type: u32,
    flags: u32,
    fs_subtype: u32,
    fs_type_name: [c_char; 16],
    mounted_on: [c_char; 1024],
    mounted_from: [c_char; 1024],
    flags_ext: u32,
    reserved: [u32; 7],
}

/// `MAXCOMLEN` in sys/param.h: the short command name's buffer.
const MAXCOMLEN: usize = 16;

/// `struct proc_bsdinfo` in `sys/proc_info.h`. The name buffers are bytes, as Darwin's `char`.
#[repr(C)]
struct ProcBsdInfo {
    flags: u32,
    status: u32,
    exit_status: u32,
    pid: u32,
    ppid: u32,
    uid: u32,
    gid: u32,
    real_uid: u32,
    real_gid: u32,
    saved_uid: u32,
    saved_gid: u32,
    reserved: u32,
    /// The executable's name, cut to 16 bytes.
    command: [u8; MAXCOMLEN],
    /// The longer name, empty when none is registered.
    name: [u8; 2 * MAXCOMLEN],
    open_files: u32,
    pgid: u32,
    job_count: u32,
    tty_device: u32,
    tty_pgid: u32,
    nice: i32,
    start_seconds: u64,
    start_microseconds: u64,
}

/// `struct proc_taskinfo` in `sys/proc_info.h`.
#[repr(C)]
struct ProcTaskInfo {
    virtual_bytes: u64,
    resident_bytes: u64,
    total_user: u64,
    total_system: u64,
    threads_user: u64,
    threads_system: u64,
    policy: i32,
    faults: i32,
    pageins: i32,
    cow_faults: i32,
    messages_sent: i32,
    messages_received: i32,
    syscalls_mach: i32,
    syscalls_unix: i32,
    context_switches: i32,
    threads: i32,
    running: i32,
    priority: i32,
}

/// `struct proc_taskallinfo`, what `PROC_PIDTASKALLINFO` fills.
#[repr(C)]
struct ProcTaskAllInfo {
    bsd: ProcBsdInfo,
    task: ProcTaskInfo,
}

/// The most pids one scan reads. `kern.maxproc` is a few thousand on a Mac.
const MAX_PIDS: usize = 16_384;

/// Room for processes started between the count and the list.
const PID_SLACK: usize = 64;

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

/// An integer sysctl, which the kernel answers as a 32-bit `int`.
fn sysctl_int(name: &CStr) -> Result<u32, PlatformError> {
    let mut value = 0_i32;
    let mut len = size_of_val(&value);
    // SAFETY: name is NUL-terminated, value is writable for len bytes, len is a separate
    // writable size_t, and a null new value with length zero asks only for a read.
    let result = unsafe {
        sysctlbyname(name.as_ptr(), (&raw mut value).cast(), &raw mut len, std::ptr::null_mut(), 0)
    };
    if result != 0 {
        return Err(os_error("sysctlbyname"));
    }
    if len != size_of_val(&value) {
        return Err(PlatformError::Invalid {
            what: "sysctl size",
            detail: format!("{name:?} gave {len} bytes"),
        });
    }
    u32::try_from(value)
        .map_err(|_| PlatformError::Invalid { what: "sysctl value", detail: format!("{name:?}") })
}

/// `name`'s integer value.
pub(crate) fn sysctl_u32(name: &'static CStr) -> Result<u32, PlatformError> {
    sysctl_int(name)
}

/// The integer value of a sysctl whose name is built at run time, such as `hw.perflevel1.*`.
pub(crate) fn sysctl_u32_named(name: &str) -> Result<u32, PlatformError> {
    let name = CString::new(name)
        .map_err(|_| PlatformError::Invalid { what: "sysctl name", detail: name.to_owned() })?;
    sysctl_int(&name)
}

/// The longest string sysctl read, bytes: the processor's name and the OS version are short.
const MAX_SYSCTL_STRING: usize = 256;

/// A string sysctl, without its NUL, decoded lossily.
pub(crate) fn sysctl_string(name: &'static CStr) -> Result<String, PlatformError> {
    let mut bytes = [0_u8; MAX_SYSCTL_STRING];
    let mut len = bytes.len();
    // SAFETY: name is NUL-terminated, bytes is writable for len bytes, len is a separate
    // writable size_t, and a null new value with length zero asks only for a read. A value
    // longer than the buffer fails with ENOMEM rather than writing past it.
    let result = unsafe {
        sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 {
        return Err(os_error("sysctlbyname"));
    }
    let text = bytes.get(..len.min(bytes.len())).unwrap_or_default();
    let text = text.split(|&byte| byte == 0).next().unwrap_or_default();
    Ok(String::from_utf8_lossy(text).into_owned())
}

/// `hw.memsize`: physical memory, bytes.
pub(crate) fn physical_bytes() -> Result<u64, PlatformError> {
    sysctl::<1>(c"hw.memsize").map(|[bytes]| bytes)
}

/// `hw.pagesize`: the VM page size, bytes (16 KB on Apple silicon).
pub(crate) fn page_bytes() -> Result<u64, PlatformError> {
    sysctl::<1>(c"hw.pagesize").map(|[bytes]| bytes)
}

/// `vm.swapusage`, or `None` where a sandbox denies the query. sys/sysctl.h's `xsw_usage`:
/// total, available and used bytes, then the page size and the encryption flag, which share
/// the fourth word.
fn swap_usage() -> Result<Option<[u64; 4]>, PlatformError> {
    match sysctl::<4>(c"vm.swapusage") {
        Ok(usage) => Ok(Some(usage)),
        Err(PlatformError::Os { code, .. }) if DENIED.iter().any(|d| i64::from(*d) == code) => {
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

/// `vm.swapusage`'s available bytes, or `None` where a sandbox denies the query: headroom then
/// counts available memory alone, as the build guard does.
pub(crate) fn swap_free_bytes() -> Result<Option<u64>, PlatformError> {
    Ok(swap_usage()?.map(|[_, available, _, _]| available))
}

/// The swap files' current size, bytes, or `None` where a sandbox denies the query.
pub(crate) fn swap_total_bytes() -> Result<Option<u64>, PlatformError> {
    Ok(swap_usage()?.map(|[total, _, _, _]| total))
}

/// Mach's CPU ticks since boot over every processor: `HOST_CPU_LOAD_INFO`'s user, system, idle
/// and nice counts, in that order.
pub(crate) fn cpu_ticks() -> Result<CpuTicks, PlatformError> {
    const HOST_CPU_LOAD_INFO: i32 = 3;
    const WORDS: u32 = 4;
    let mut ticks = [0_u32; 4];
    let mut count = WORDS;
    // SAFETY: mach_host_self takes no arguments and returns a send right for this task.
    let host = unsafe { mach_host_self() };
    // SAFETY: host is live, ticks has room for count natural_t words, and the separate in and
    // out count stays writable throughout the call.
    let result = unsafe {
        host_statistics(host, HOST_CPU_LOAD_INFO, ticks.as_mut_ptr().cast(), &raw mut count)
    };
    // SAFETY: libSystem sets this task's port name before any application code runs.
    let task = unsafe { mach_task_self_ };
    // SAFETY: this task owns one reference from mach_host_self, released exactly once, even
    // when the statistics call failed.
    let released = unsafe { mach_port_deallocate(task, host) };
    if result != 0 {
        return Err(PlatformError::Os { call: "host_statistics", code: i64::from(result) });
    }
    if count != WORDS {
        return Err(PlatformError::Invalid {
            what: "host_cpu_load_info",
            detail: format!("{count} of {WORDS} words"),
        });
    }
    if released != 0 {
        return Err(PlatformError::Os { call: "mach_port_deallocate", code: i64::from(released) });
    }
    let [user, system, idle, nice] = ticks;
    Ok(CpuTicks { user, system, idle, nice })
}

/// Free (to this user) and total bytes of the volume that holds `path`.
pub(crate) fn volume(path: &Path) -> Result<Volume, PlatformError> {
    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| PlatformError::Invalid { what: "path", detail: "holds a NUL".into() })?;
    let mut stat = std::mem::MaybeUninit::<StatFs>::zeroed();
    // SAFETY: path is NUL-terminated and stat is writable for one statfs, the layout the arm64
    // symbol fills.
    let result = unsafe { statfs(path.as_ptr(), stat.as_mut_ptr()) };
    if result != 0 {
        return Err(os_error("statfs"));
    }
    // SAFETY: statfs returned 0, so it filled the whole struct; zeroed memory is valid for
    // every field in any case.
    let stat = unsafe { stat.assume_init() };
    let block = u64::from(stat.block_size);
    Ok(Volume {
        free_bytes: stat.blocks_available.saturating_mul(block),
        total_bytes: stat.blocks.saturating_mul(block),
    })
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

/// Every process this user may read, at most [`MAX_PIDS`] of them. libproc lists every pid,
/// but answers `PROC_PIDTASKALLINFO` for another user's process only to root (xnu's
/// `proc_info.c` checks the same user), so those, and any process that exits during the scan,
/// are left out.
pub(crate) fn processes() -> Result<Vec<Process>, PlatformError> {
    // SAFETY: a null buffer with size zero asks only for the number of pids.
    let estimate = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    let estimate = usize::try_from(estimate).map_err(|_| os_error("proc_listallpids"))?;
    let mut pids = vec![0_i32; estimate.saturating_add(PID_SLACK).min(MAX_PIDS)];
    let bytes = i32::try_from(size_of_val(pids.as_slice()))
        .map_err(|_| PlatformError::Invalid { what: "pid list", detail: "size".into() })?;
    // SAFETY: pids is writable for bytes bytes, and the call writes no more than that.
    let count = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    let count = usize::try_from(count).map_err(|_| os_error("proc_listallpids"))?;
    pids.truncate(count);
    Ok(pids.into_iter().filter_map(process).collect())
}

/// One process's pid, parent, name and resident size, or `None` when libproc refuses it.
fn process(pid: i32) -> Option<Process> {
    const PROC_PIDTASKALLINFO: i32 = 2;
    let mut info = std::mem::MaybeUninit::<ProcTaskAllInfo>::zeroed();
    let size = i32::try_from(size_of::<ProcTaskAllInfo>()).ok()?;
    // SAFETY: info is writable for size bytes, one proc_taskallinfo, the layout flavor 2 fills.
    let written =
        unsafe { proc_pidinfo(pid, PROC_PIDTASKALLINFO, 0, info.as_mut_ptr().cast(), size) };
    if written != size {
        return None;
    }
    // SAFETY: the call wrote the whole struct; zeroed memory is valid for every field anyway.
    let info = unsafe { info.assume_init() };
    let name = if info.bsd.name.first().is_some_and(|&byte| byte != 0) {
        c_text(&info.bsd.name)
    } else {
        c_text(&info.bsd.command)
    };
    Some(Process {
        pid: info.bsd.pid,
        ppid: info.bsd.ppid,
        name,
        resident_bytes: info.task.resident_bytes,
    })
}

/// A fixed C string buffer's text up to its first NUL, decoded lossily.
fn c_text(bytes: &[u8]) -> String {
    let text = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
    String::from_utf8_lossy(text).into_owned()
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

/// The seconds east of UTC in force at `at`, seconds since the Unix epoch, in the zone of the
/// `TZ` variable or, without one, the system's. libSystem answers UTC for a zone it cannot read.
pub(crate) fn utc_offset_seconds(at: i64) -> Result<i64, PlatformError> {
    let mut local = std::mem::MaybeUninit::<LocalTm>::zeroed();
    // SAFETY: at is a readable time_t and local is writable for one struct tm, both for the
    // whole call, which keeps neither. Threads may call it at once: Apple's Libc guards the zone
    // with a lock of its own. Libc before 1725 (macOS 26) reads TZ with no lock, so no thread may
    // change the environment meanwhile: none does, since clippy.toml bans set_var and remove_var.
    let filled = unsafe { localtime_r(&raw const at, local.as_mut_ptr()) };
    if filled.is_null() {
        return Err(os_error("localtime_r"));
    }
    // SAFETY: localtime_r returned its result, so it filled the whole struct; zeroed memory is
    // valid for every field in any case.
    let local = unsafe { local.assume_init() };
    Ok(local.utc_offset)
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;
    use std::time::Duration;

    use super::{VmStatistics64, page_bytes, physical_bytes, platform_uuid, swap_free_bytes};

    #[test]
    fn statfs_has_the_64_bit_inode_layout() {
        assert_eq!(size_of::<super::StatFs>(), 2_168, "struct statfs bytes");
        assert_eq!(offset_of!(super::StatFs, blocks), 8, "f_blocks");
        assert_eq!(offset_of!(super::StatFs, blocks_available), 24, "f_bavail");
        assert_eq!(offset_of!(super::StatFs, fs_type_name), 72, "f_fstypename");
        assert_eq!(offset_of!(super::StatFs, flags_ext), 2_136, "f_flags_ext");
    }

    #[test]
    fn the_process_info_has_libprocs_layout() {
        assert_eq!(size_of::<super::ProcBsdInfo>(), 136, "struct proc_bsdinfo bytes");
        assert_eq!(offset_of!(super::ProcBsdInfo, ppid), 16, "pbi_ppid");
        assert_eq!(offset_of!(super::ProcBsdInfo, command), 48, "pbi_comm");
        assert_eq!(offset_of!(super::ProcBsdInfo, name), 64, "pbi_name");
        assert_eq!(size_of::<super::ProcTaskInfo>(), 96, "struct proc_taskinfo bytes");
        assert_eq!(offset_of!(super::ProcTaskInfo, resident_bytes), 8, "pti_resident_size");
        assert_eq!(size_of::<super::ProcTaskAllInfo>(), 232, "struct proc_taskallinfo bytes");
        assert_eq!(offset_of!(super::ProcTaskAllInfo, task), 136, "ptinfo");
        assert_eq!(super::c_text(b"Safari\0\0junk"), "Safari", "up to the first NUL");
        assert_eq!(super::c_text(b"full"), "full", "no NUL at all");
    }

    #[test]
    fn the_local_time_has_struct_tms_layout() {
        assert_eq!(size_of::<super::LocalTm>(), 56, "struct tm bytes");
        assert_eq!(offset_of!(super::LocalTm, utc_offset), 40, "tm_gmtoff");
        assert_eq!(offset_of!(super::LocalTm, zone), 48, "tm_zone");
        assert!(
            super::utc_offset_seconds(1 << 60).is_err(),
            "a year past an int has no local time"
        );
    }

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
