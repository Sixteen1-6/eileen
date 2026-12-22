//! Integration tests of `eileen-audio` through its public API: the audio component's end of the
//! speech pipe over the in-memory transport, with a scripted stand-in for the speech process
//! (WP4 acceptance 15), its playback of the stand-in's PCM on a `CaptureSink`, and what it does
//! when the speakers' device is lost or changed. Each module is `cfg(test)`, so clippy holds it to
//! the test rules.

#[cfg(test)]
mod lost_device;
#[cfg(test)]
mod playback_link;
#[cfg(test)]
mod speech_pipe;
#[cfg(test)]
mod support;
