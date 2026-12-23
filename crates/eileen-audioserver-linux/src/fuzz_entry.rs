//! The entry point of the fuzz target this crate owns (BUILD.md section 4.7), `audioserver_packet`:
//! bytes from the audio server's socket, whose packets carry the names and properties that other
//! apps' clients give themselves and their streams. Its seed corpus under
//! `fuzz/corpus/audioserver_packet/` replays through it as an ordinary test (`it::fuzz_corpus`).
//! It returns `Ok` for every input that keeps the invariants it guards and `Err` naming the broken
//! one; it never panics. The cargo-fuzz target, `fuzz/fuzz_targets/audioserver_packet.rs`, turns an
//! `Err` into a failure. The crate builds only on Linux, so the corpus replays only there.

use crate::packet::{self, DESCRIPTOR, Frame, MAX_FRAME};
use crate::tagstruct::{Reader, Value, Writer};

/// Bytes as the client reads them from the socket: frames, each a descriptor and its bytes, until
/// a descriptor is refused or the bytes run out, and the whole input as one packet's payload too.
/// A frame taken is within the cap and not empty, and a packet frame, framed again, reads back as
/// the same frame. Every payload's values, read until one does not read, write back to exactly
/// the bytes they were read from, so the reader takes no byte twice, skips none and stops at the
/// end; and a packet's command and tag are its first two values.
pub fn audioserver_packet(data: &[u8]) -> Result<(), &'static str> {
    values_write_back(data)?;
    let mut rest = data;
    while let Some((head, after)) = rest.split_first_chunk::<DESCRIPTOR>() {
        let Ok(frame) = packet::descriptor(*head) else { return Ok(()) };
        if frame.length() == 0 || frame.length() > MAX_FRAME {
            return Err("a frame was taken that is empty or over the cap");
        }
        let length =
            usize::try_from(frame.length()).map_err(|_| "a frame's length fits no usize")?;
        let Some((payload, next)) = after.split_at_checked(length) else { return Ok(()) };
        if let Frame::Packet { .. } = frame {
            let again = packet::frame(payload).map_err(|_| "a packet read could not be framed")?;
            let reread = again.first_chunk::<DESCRIPTOR>().map(|head| packet::descriptor(*head));
            if reread != Some(Ok(frame)) {
                return Err("a packet framed again does not read back as the same frame");
            }
            values_write_back(payload)?;
            if let Ok(message) = packet::message(payload) {
                let mut first = Reader::new(payload);
                if (first.value(), first.value())
                    != (Ok(Value::U32(message.command)), Ok(Value::U32(message.tag)))
                {
                    return Err("a packet's command and tag are not its first two values");
                }
            }
        }
        rest = next;
    }
    Ok(())
}

/// Reads `payload`'s values until one does not read, and checks they write back to the bytes
/// they came from.
fn values_write_back(payload: &[u8]) -> Result<(), &'static str> {
    let mut reader = Reader::new(payload);
    let mut writer = Writer::new();
    loop {
        let mut next = reader.clone();
        let Ok(value) = next.value() else { break };
        writer.put(&value);
        reader = next;
    }
    let read =
        payload.len().checked_sub(reader.rest().len()).ok_or("the reader read past the end")?;
    if payload.get(..read) == Some(writer.into_bytes().as_slice()) {
        Ok(())
    } else {
        Err("values read from a payload do not write back to its bytes")
    }
}
