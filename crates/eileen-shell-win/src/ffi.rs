//! The crate's only unsafe code: the Win32 calls of the shell thread. Every function in these
//! modules is safe to call; each unsafe block holds one operation and says why its
//! preconditions hold.

pub(crate) mod raw_input;
pub(crate) mod window;
