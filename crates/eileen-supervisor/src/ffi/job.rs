//! The Win32 calls behind each child's own Job Object (decision D86): the job with its limits
//! and completion port, putting a suspended child in it and resuming the child, killing the
//! job, reading its messages, and asking whether a process is in it.

use std::io;
use std::os::windows::io::{AsRawHandle as _, BorrowedHandle, FromRawHandle as _, OwnedHandle};

use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::IO::{
    CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED, PostQueuedCompletionStatus,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT,
    JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectAssociateCompletionPortInformation,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::SystemServices::{
    JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO, JOB_OBJECT_MSG_JOB_MEMORY_LIMIT,
};
use windows::Win32::System::Threading::{
    INFINITE, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};
use windows::core::BOOL;

use super::pipe::os_error;

/// The completion key the job's own messages carry.
const JOB_KEY: usize = 1;
/// The completion key of the packet that tells the port's reader to stop.
const STOP_KEY: usize = 2;

/// What the job's completion port said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobMessage {
    /// No process is left in the job.
    Empty,
    /// The job reached its memory limit.
    MemoryLimit,
    /// The supervisor asked the reader to stop.
    Stop,
    /// Any other message, which nothing here acts on.
    Other,
}

/// A Job Object and the completion port it reports to.
#[derive(Debug)]
pub(crate) struct Job {
    pub(crate) job: OwnedHandle,
    pub(crate) port: OwnedHandle,
}

fn size_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

impl Job {
    /// A job that kills every process in it when its last handle closes, lets a process break
    /// away only when `breakaway_ok`, caps the memory its processes commit together at
    /// `memory_limit_mb` when given, and reports to a completion port of its own.
    pub(crate) fn new(breakaway_ok: bool, memory_limit_mb: Option<u32>) -> io::Result<Self> {
        // SAFETY: an unnamed job with default security; the call returns a new handle or an
        // error.
        let job = unsafe { CreateJobObjectW(None, None) }.map_err(os_error)?;
        // SAFETY: CreateJobObjectW just returned this handle to this process, which owns it
        // alone.
        let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
        // SAFETY: a new completion port, associated with no file; the call returns a new
        // handle or an error.
        let port = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
            .map_err(os_error)?;
        // SAFETY: CreateIoCompletionPort just returned this handle to this process, which owns
        // it alone.
        let port = unsafe { OwnedHandle::from_raw_handle(port.0) };
        let associate = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
            CompletionKey: std::ptr::without_provenance_mut(JOB_KEY),
            CompletionPort: HANDLE(port.as_raw_handle()),
        };
        // SAFETY: the job handle is open, and `associate` is the structure this class takes,
        // alive across the call, with its size.
        unsafe {
            SetInformationJobObject(
                HANDLE(job.as_raw_handle()),
                JobObjectAssociateCompletionPortInformation,
                (&raw const associate).cast(),
                size_u32::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>(),
            )
        }
        .map_err(os_error)?;
        let mut flags: JOB_OBJECT_LIMIT = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if breakaway_ok {
            flags |= JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if let Some(mb) = memory_limit_mb {
            flags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
            limits.JobMemoryLimit =
                usize::try_from(u64::from(mb).saturating_mul(1024 * 1024)).unwrap_or(usize::MAX);
        }
        limits.BasicLimitInformation.LimitFlags = flags;
        // SAFETY: the job handle is open, and `limits` is the structure this class takes,
        // alive across the call, with its size.
        unsafe {
            SetInformationJobObject(
                HANDLE(job.as_raw_handle()),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
            )
        }
        .map_err(os_error)?;
        Ok(Self { job, port })
    }

    /// Puts `process`, created suspended, in the job.
    pub(crate) fn assign(&self, process: BorrowedHandle<'_>) -> io::Result<()> {
        // SAFETY: both handles are open across the call: the job's by `self`, the process's by
        // the borrow.
        unsafe {
            AssignProcessToJobObject(
                HANDLE(self.job.as_raw_handle()),
                HANDLE(process.as_raw_handle()),
            )
        }
        .map_err(os_error)
    }
}

/// Kills every process in the job `job`.
pub(crate) fn terminate(job: BorrowedHandle<'_>) -> io::Result<()> {
    // SAFETY: the borrow keeps the job handle open across the call.
    unsafe { TerminateJobObject(HANDLE(job.as_raw_handle()), 1) }.map_err(os_error)
}

/// Whether `process` is in the job `job`.
pub(crate) fn contains(job: BorrowedHandle<'_>, process: BorrowedHandle<'_>) -> io::Result<bool> {
    let mut inside = BOOL::default();
    // SAFETY: the borrows keep both handles open across the call, and `inside` is writable.
    unsafe {
        IsProcessInJob(
            HANDLE(process.as_raw_handle()),
            Some(HANDLE(job.as_raw_handle())),
            &raw mut inside,
        )
    }
    .map_err(os_error)?;
    Ok(inside.as_bool())
}

/// How many processes are in the job `job` now. The job's own message that it is empty may
/// never arrive, since the OS does not guarantee job messages, so a waiter asks this as well.
pub(crate) fn active_processes(job: BorrowedHandle<'_>) -> io::Result<u32> {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: the borrow keeps the job handle open across the call, and `info` is the writable
    // structure this class fills, with its size.
    unsafe {
        QueryInformationJobObject(
            Some(HANDLE(job.as_raw_handle())),
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast(),
            size_u32::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>(),
            None,
        )
    }
    .map_err(os_error)?;
    Ok(info.ActiveProcesses)
}

/// Waits for the next message on the job's port `port`. Only the thread that reads the port
/// calls it; [`stop_reader`] wakes it.
pub(crate) fn next_message(port: BorrowedHandle<'_>) -> io::Result<JobMessage> {
    let mut code: u32 = 0;
    let mut key: usize = 0;
    let mut overlapped: *mut OVERLAPPED = std::ptr::null_mut();
    // SAFETY: the borrow keeps the port open across the call, and the three outputs are
    // writable.
    unsafe {
        GetQueuedCompletionStatus(
            HANDLE(port.as_raw_handle()),
            &raw mut code,
            &raw mut key,
            &raw mut overlapped,
            INFINITE,
        )
    }
    .map_err(os_error)?;
    Ok(match (key, code) {
        (STOP_KEY, _) => JobMessage::Stop,
        (JOB_KEY, JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO) => JobMessage::Empty,
        (JOB_KEY, JOB_OBJECT_MSG_JOB_MEMORY_LIMIT) => JobMessage::MemoryLimit,
        _ => JobMessage::Other,
    })
}

/// Posts the packet that makes [`next_message`] answer [`JobMessage::Stop`].
pub(crate) fn stop_reader(port: BorrowedHandle<'_>) -> io::Result<()> {
    // SAFETY: the borrow keeps the port open across the call; the packet carries no overlapped
    // structure.
    unsafe { PostQueuedCompletionStatus(HANDLE(port.as_raw_handle()), 0, STOP_KEY, None) }
        .map_err(os_error)
}

/// Resumes every thread of process `pid`, created suspended; an error when it has none.
pub(crate) fn resume_threads(pid: u32) -> io::Result<()> {
    // SAFETY: a snapshot of every thread on the system; the process argument is ignored.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }.map_err(os_error)?;
    // SAFETY: CreateToolhelp32Snapshot just returned this handle to this process, which owns
    // it alone.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = THREADENTRY32 { dwSize: size_u32::<THREADENTRY32>(), ..Default::default() };
    // SAFETY: the snapshot is open and `entry` is writable with its size set.
    let mut more = unsafe { Thread32First(HANDLE(snapshot.as_raw_handle()), &raw mut entry) };
    let mut resumed = 0_u32;
    loop {
        match more {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
            Err(e) => return Err(os_error(e)),
        }
        if entry.th32OwnerProcessID == pid {
            // SAFETY: opens a thread id the snapshot listed, with no handle inheritance; the
            // call returns a new handle or an error.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) }
                .map_err(os_error)?;
            // SAFETY: OpenThread just returned this handle to this process, which owns it
            // alone.
            let thread = unsafe { OwnedHandle::from_raw_handle(thread.0) };
            // SAFETY: the thread handle is open with the right to resume it.
            if unsafe { ResumeThread(HANDLE(thread.as_raw_handle())) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            resumed += 1;
        }
        // SAFETY: as for Thread32First.
        more = unsafe { Thread32Next(HANDLE(snapshot.as_raw_handle()), &raw mut entry) };
    }
    if resumed == 0 {
        return Err(io::Error::other(format!("no thread of process {pid} to resume")));
    }
    Ok(())
}
