//! The entry point of the fuzz target this crate owns (BUILD.md section 4.7), `audioserver_packet`:
//! bytes from the audio server's socket, whose packets carry the names and properties that other
//! apps' clients give themselves and their streams. Its seed corpus under
//! `fuzz/corpus/audioserver_packet/` replays through it as an ordinary test (`it::fuzz_corpus`).
//! It returns `Ok` for every input that keeps the invariants it guards and `Err` naming the broken
//! one; it never panics. The cargo-fuzz target, `fuzz/fuzz_targets/audioserver_packet.rs`, turns an
//! `Err` into a failure. The crate builds only on Linux, so the corpus replays only there.

use crate::defaults;
use crate::info::{self, NO_INDEX};
use crate::packet::{self, DESCRIPTOR, Frame, MAX_FRAME};
use crate::playback::{self, Heard, PLAYBACK_EVENTS};
use crate::record::{self, RECORD_EVENTS};
use crate::tagstruct::{Reader, Value, Writer};

/// Bytes as the client reads them from the socket: frames, each a descriptor and its bytes, until
/// a descriptor is refused or the bytes run out, and the whole input as one packet's payload too.
/// A frame taken is within the cap and not empty, and a packet frame, framed again, reads back as
/// the same frame. Every payload's values, read until one does not read, write back to exactly
/// the bytes they were read from, so the reader takes no byte twice, skips none and stops at the
/// end; a packet's command and tag are its first two values; and the decoders of the server's
/// information and a device's, run over the body after them, take each field they keep from
/// its place, as the values read one by one have it, and so do the decoders of a record stream's
/// creation and events and a playback stream's creation, requests and events; the event of the
/// server's own change is told of no other packet; and an audio frame decodes to one sample for
/// each four of its bytes, each the little-endian float of them, bit for bit.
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
        if let Frame::Audio { .. } = frame {
            samples_are_bytes(payload)?;
        }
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
                decoders_agree(&message.body)?;
                record_agrees(message.command, &message.body)?;
                playback_agrees(message.command, &message.body)?;
                server_change_agrees(message.command, &message.body)?;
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

/// Runs the three replies' decoders over `body` and checks each field one keeps against the value
/// at its place among `body`'s values read one by one, as far as they read.
fn decoders_agree(body: &Reader<'_>) -> Result<(), &'static str> {
    let mut reader = body.clone();
    let values: Vec<Value> = std::iter::from_fn(|| reader.value().ok()).take(10).collect();
    let at = |place: usize| values.get(place).cloned();
    let name_at = |place| match at(place) {
        Some(Value::String(name)) => Some(info::named(name)),
        _ => None,
    };
    let described_at = |place| match at(place) {
        Some(Value::String(description)) => Some(info::described(description)),
        _ => None,
    };
    let device_at = |index, name: &str, description, spec| {
        at(0) == Some(Value::U32(index))
            && at(1) == Some(Value::String(Some(name.to_owned())))
            && described_at(2) == Some(description)
            && at(3) == Some(Value::SampleSpec(spec))
    };
    if let Ok(server) = info::server_info(&mut body.clone())
        && (at(4) != Some(Value::SampleSpec(server.sample_spec))
            || name_at(5) != Some(server.default_sink)
            || name_at(6) != Some(server.default_source))
    {
        return Err("the server's information takes a field from another place");
    }
    if let Ok(sink) = info::sink_info(&mut body.clone())
        && !(device_at(sink.index, &sink.name, sink.description, sink.sample_spec)
            && at(4) == Some(Value::ChannelMap(sink.channel_map))
            && name_at(9) == Some(sink.monitor_source_name))
    {
        return Err("a sink's information takes a field from another place");
    }
    if let Ok(source) = info::source_info(&mut body.clone())
        && !(device_at(source.index, &source.name, source.description, source.sample_spec)
            && at(8) == Some(Value::U32(source.monitor_of_sink.unwrap_or(NO_INDEX))))
    {
        return Err("a source's information takes a field from another place");
    }
    Ok(())
}

/// Decodes an audio frame's `payload` as a record stream does, and checks each sample against
/// the four bytes it came from.
fn samples_are_bytes(payload: &[u8]) -> Result<(), &'static str> {
    let mut samples = vec![0.0; payload.len() / 4];
    let decoded = record::decode(payload, &mut samples);
    let (words, _partial) = payload.as_chunks::<4>();
    if decoded.len() == words.len()
        && decoded.iter().zip(words).all(|(sample, word)| sample.to_le_bytes() == *word)
    {
        Ok(())
    } else {
        Err("an audio frame's samples are not its bytes, four by four")
    }
}

/// Runs a record stream's decoders over a packet of command `command` and body `body`, and checks
/// each field they keep against its place among `body`'s values read one by one.
fn record_agrees(command: u32, body: &Reader<'_>) -> Result<(), &'static str> {
    let mut reader = body.clone();
    let values: Vec<Value> = std::iter::from_fn(|| reader.value().ok()).take(8).collect();
    let at = |place: usize| values.get(place).cloned();
    let name_at = |place| match at(place) {
        Some(Value::String(name)) => Some(info::named(name)),
        _ => None,
    };
    if let Ok(created) = record::created(&mut body.clone())
        && (at(0) != Some(Value::U32(created.channel))
            || at(3) != Some(Value::U32(created.fragsize))
            || at(4) != Some(Value::SampleSpec(created.sample_spec))
            || name_at(7) != Some(created.source))
    {
        return Err("a record stream's creation takes a field from another place");
    }
    for events in [RECORD_EVENTS, PLAYBACK_EVENTS] {
        let [_, moved, suspended] = events;
        if let Ok(Some((channel, troubles))) = record::event(events, command, &mut body.clone())
            && (at(0) != Some(Value::U32(channel))
                || (command == suspended && at(1) != Some(Value::Bool(true)))
                || (command == moved
                    && at(3) != Some(Value::Bool(troubles.contains(&record::Trouble::Suspended)))))
        {
            return Err("a stream's event takes a field from another place");
        }
    }
    Ok(())
}

/// Runs a playback stream's decoders over a packet of command `command` and body `body`, and
/// checks each field they keep against its place among `body`'s values read one by one.
fn playback_agrees(command: u32, body: &Reader<'_>) -> Result<(), &'static str> {
    let mut reader = body.clone();
    let values: Vec<Value> = std::iter::from_fn(|| reader.value().ok()).take(8).collect();
    let at = |place: usize| values.get(place).cloned();
    if let Ok(created) = playback::created(&mut body.clone())
        && (at(0) != Some(Value::U32(created.channel))
            || at(2) != Some(Value::U32(created.missing))
            || at(4) != Some(Value::U32(created.tlength))
            || at(7) != Some(Value::SampleSpec(created.sample_spec)))
    {
        return Err("a playback stream's creation takes a field from another place");
    }
    if let Ok(Some((channel, heard))) = playback::event(command, &mut body.clone())
        && (at(0) != Some(Value::U32(channel))
            || matches!(heard, Heard::Request(bytes) if at(1) != Some(Value::U32(bytes))))
    {
        return Err("a playback stream's request or event takes a field from another place");
    }
    Ok(())
}

/// Checks that a packet of command `command` and body `body` is taken for a change of the server's
/// own facility exactly when it is an event whose first value says so, by its facility, the low
/// four bits, and its type, the next two.
fn server_change_agrees(command: u32, body: &Reader<'_>) -> Result<(), &'static str> {
    let changed = |event: u32| event % 16 == 7 && event / 16 % 4 == 1;
    let due = command == packet::SUBSCRIBE_EVENT
        && matches!(body.clone().value(), Ok(Value::U32(event)) if changed(event));
    if defaults::server_changed(command, &mut body.clone()) == due {
        Ok(())
    } else {
        Err("the server's change is told of another packet, or missed")
    }
}
