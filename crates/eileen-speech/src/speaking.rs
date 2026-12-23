//! Not built yet: the rules of Eileen's speech on the connection's task: which clause is next, how
//! far its sound may run ahead of playback, and what a `Cancel` takes back.
//!
//! It keeps the next [`Say`](crate::synth::Say) until the thread has ended the one before. The
//! last frame of a clause's sound leaves with its `ClauseReady`, so the speaker never runs dry
//! between the two. A voice that keeps failing gives clauses with nothing to hear, never a silence
//! the core waits on, and the process ends once at a quiet moment to have it loaded again. Quiet is
//! more than no open turn and an empty outbox at that instant: an end that was said and has not
//! left the process yet would go with it ([`Unfit::Failing`](crate::lane::Unfit::Failing)).
