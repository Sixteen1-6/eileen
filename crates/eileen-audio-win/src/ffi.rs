//! The crate's only unsafe code: joining and leaving an MMCSS task. Both functions are safe to
//! call; each unsafe block holds one operation and says why its preconditions hold.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};
use windows::core::w;

/// Joins the calling thread to MMCSS' `Pro Audio` task; `None` when Windows refused.
pub(crate) fn join_pro_audio() -> Option<HANDLE> {
    let mut index: u32 = 0;
    // SAFETY: the task's name is a NUL-terminated wide string that lives as long as the program,
    // and `index` is a writable u32 the call may fill.
    unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &raw mut index) }.ok()
}

/// Takes the calling thread out of the MMCSS task it joined with `handle`.
pub(crate) fn leave(handle: HANDLE) {
    // SAFETY: the one caller, `AudioThreadBoost`'s drop, passes a handle that
    // AvSetMmThreadCharacteristicsW gave on this same thread, once.
    let _left = unsafe { AvRevertMmThreadCharacteristics(handle) };
}
