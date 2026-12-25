//! The calls into macOS' frameworks: Core Foundation's objects (`cf`), and Core Text's fonts,
//! paragraphs and lines (`text`). Each becomes a safe function.

mod cf;
mod text;

pub(crate) use text::{Font, Line, Paragraph};
