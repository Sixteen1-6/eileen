//! Not built yet: the recognizer's thread, `eileen-asr`, which runs one
//! [`Decoder`](crate::decoder::Decoder) for every source, and the
//! [`Recognizer`](crate::listen::Recognizer) that hands it one source's windows.
//!
//! One queue of at most 8,192 [`Item`](crate::decoder::Item)s; a turn that finds it full ends
//! without words. The microphone's items go first. Three failures in a row, or a thread that is
//! gone, are [`Unfit::Failing`](crate::lane::Unfit), and a call of over 30 s is `Stuck`.
