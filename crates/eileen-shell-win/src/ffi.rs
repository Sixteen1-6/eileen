//! The shell's only unsafe code: its Win32 calls, a module for each part of the shell. Every
//! function here is safe to call; each unsafe block holds one operation and says why its
//! preconditions hold.

pub(crate) mod zone;
