//! Not built yet: the real engines, loaded and warmed up one at a time before the connection
//! opens, with every missing model named at once.
//!
//! A load that hangs cannot give up by itself, so a small thread beside it watches the 100 s it
//! may take and names the engine that was slow; the core allows 120 s. On every way out each
//! engine's thread is stopped and joined first, for at most 1.5 s in all, so that its session is
//! gone before `main` returns.
