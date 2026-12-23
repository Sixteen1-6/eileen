//! The server's information and one device's, from the replies to `GET_SERVER_INFO`,
//! `GET_SINK_INFO` and `GET_SOURCE_INFO` as `PulseAudio` 17.0 writes them
//! (`command_get_server_info`, `sink_fill_tagstruct` and `source_fill_tagstruct` in
//! `pulsecore/protocol-native.c`), and `pipewire-pulse` 1.4.0 too (`do_get_server_info`,
//! `fill_sink_info` and `fill_source_info` in `module-protocol-pulse/pulse-server.c`).
//!
//! Each decoder reads as far as the last field it keeps and leaves the rest unread. The fields it
//! takes come first in their reply, at the same places in every protocol version from
//! [`OLDEST_VERSION`](crate::OLDEST_VERSION), the oldest the handshake takes, and whatever
//! depends on the version (a device's properties from 13, the server's channel map and a
//! device's base volume from 15, its ports from 16, its formats from 21) comes after them, so no
//! decoder takes a field that the negotiated version could lack or move.
//!
//! A name is `None` when the server gives none: the null string, as `PulseAudio` gives for no
//! default; an empty one, as `pipewire-pulse` gives before it has the graph; or the name that
//! stands for whatever is default, as `pipewire-pulse` gives when it has no such device
//! (`@DEFAULT_SINK@`, `@DEFAULT_SOURCE@`, `@DEFAULT_MONITOR@`), which no device can have, since
//! `@` is not in a valid name (`pa_namereg_is_valid_name`). A device's description, the name its
//! user sees, is `None` when it is the null string or an empty one. No name or description the
//! server sends goes into an error.

use eileen_platform::Deadline;

use crate::client::AudioServer;
use crate::error::AudioServerError;
use crate::packet;
use crate::tagstruct::{Reader, SampleSpec, TagError, Value};

/// `PA_INVALID_INDEX`: no index, as a request by name sends and a source that monitors no sink
/// has.
pub(crate) const NO_INDEX: u32 = u32::MAX;

/// What each request's errors name.
pub(crate) const SERVER_INFO: &str = "the audio server's information";
const SINK_INFO: &str = "the audio server's sink";
const SOURCE_INFO: &str = "the audio server's source";

/// The server's defaults, from `GET_SERVER_INFO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    /// The default sink's name: where sound plays unless a stream asks for another sink.
    pub default_sink: Option<String>,
    /// The default source's name: where a recording stream records unless it asks for another.
    pub default_source: Option<String>,
    /// The sample spec the server mixes at unless told otherwise.
    pub sample_spec: SampleSpec,
}

/// A sink, from `GET_SINK_INFO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkInfo {
    /// Its index, which the server does not reuse while it runs.
    pub index: u32,
    /// Its name.
    pub name: String,
    /// Its description, the name its user sees ("USB Headset"), which may carry the user's
    /// name; `None` when the server gives none or an empty one.
    pub description: Option<String>,
    /// The name of the source that records what it plays: the reference echo cancellation
    /// needs, as WASAPI's loopback is on Windows.
    pub monitor_source_name: Option<String>,
    /// Its sample spec.
    pub sample_spec: SampleSpec,
    /// Its channel map: each channel's position (`pa_channel_position_t`).
    pub channel_map: Vec<u8>,
}

/// A source, from `GET_SOURCE_INFO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceInfo {
    /// Its index.
    pub index: u32,
    /// Its name.
    pub name: String,
    /// Its description, as a sink's is ([`SinkInfo::description`]).
    pub description: Option<String>,
    /// The index of the sink it monitors, for a sink's monitor; `None` for a microphone or
    /// another source that records from outside the server.
    pub monitor_of_sink: Option<u32>,
    /// Its sample spec.
    pub sample_spec: SampleSpec,
}

impl AudioServer {
    /// The server's defaults, within `deadline`.
    pub fn server_info(&self, deadline: Deadline) -> Result<ServerInfo, AudioServerError> {
        let body = self.request(SERVER_INFO, packet::GET_SERVER_INFO, Vec::new(), deadline)?;
        server_info(&mut Reader::new(&body)).map_err(AudioServerError::invalid(SERVER_INFO))
    }

    /// The sink named `name`, within `deadline`; [`AudioServerError::NotFound`] when the server
    /// has none of that name. A name with a NUL is refused before anything is sent, since the
    /// protocol's strings end at their first.
    pub fn sink_by_name(
        &self,
        name: &str,
        deadline: Deadline,
    ) -> Result<SinkInfo, AudioServerError> {
        let values = by_name(SINK_INFO, name)?;
        let body = self.request(SINK_INFO, packet::GET_SINK_INFO, values, deadline)?;
        sink_info(&mut Reader::new(&body)).map_err(AudioServerError::invalid(SINK_INFO))
    }

    /// The source named `name`, within `deadline`, as [`AudioServer::sink_by_name`] finds a
    /// sink; a sink's monitor is a source.
    pub fn source_by_name(
        &self,
        name: &str,
        deadline: Deadline,
    ) -> Result<SourceInfo, AudioServerError> {
        let values = by_name(SOURCE_INFO, name)?;
        let body = self.request(SOURCE_INFO, packet::GET_SOURCE_INFO, values, deadline)?;
        source_info(&mut Reader::new(&body)).map_err(AudioServerError::invalid(SOURCE_INFO))
    }
}

/// A request's values for the device named `name`: no index, then the name.
fn by_name(what: &'static str, name: &str) -> Result<Vec<Value>, AudioServerError> {
    if name.contains('\0') {
        let detail = "a name with a NUL, which the protocol would cut short".to_owned();
        return Err(AudioServerError::Invalid { what, detail });
    }
    Ok(vec![Value::U32(NO_INDEX), Value::String(Some(name.to_owned()))])
}

/// Reads `GET_SERVER_INFO`'s reply as far as the default source.
pub(crate) fn server_info(reply: &mut Reader<'_>) -> Result<ServerInfo, TagError> {
    // The server's name and version, the user's name and the host's.
    for _skipped in 0..4 {
        reply.string()?;
    }
    let sample_spec = reply.sample_spec()?;
    let default_sink = named(reply.string()?);
    let default_source = named(reply.string()?);
    Ok(ServerInfo { default_sink, default_source, sample_spec })
}

/// Reads `GET_SINK_INFO`'s reply as far as the monitor source's name.
pub(crate) fn sink_info(reply: &mut Reader<'_>) -> Result<SinkInfo, TagError> {
    let Device { index, name, description, sample_spec, channel_map } = device(reply)?;
    // The monitor source's index, which `pipewire-pulse` gives as the sink's own.
    reply.u32()?;
    let monitor_source_name = named(reply.string()?);
    Ok(SinkInfo { index, name, description, monitor_source_name, sample_spec, channel_map })
}

/// Reads `GET_SOURCE_INFO`'s reply as far as the index of the sink it monitors.
pub(crate) fn source_info(reply: &mut Reader<'_>) -> Result<SourceInfo, TagError> {
    let Device { index, name, description, sample_spec, .. } = device(reply)?;
    let monitor_of_sink = Some(reply.u32()?).filter(|&sink| sink != NO_INDEX);
    Ok(SourceInfo { index, name, description, monitor_of_sink, sample_spec })
}

/// The fields a sink's reply and a source's begin with.
struct Device {
    index: u32,
    name: String,
    description: Option<String>,
    sample_spec: SampleSpec,
    channel_map: Vec<u8>,
}

/// Reads the fields a sink's reply and a source's begin with, as far as the mute: the index, the
/// name, the description, the sample spec and the channel map, with the owner module, the volume
/// and the mute after them skipped.
fn device(reply: &mut Reader<'_>) -> Result<Device, TagError> {
    let index = reply.u32()?;
    let name = reply.string()?.ok_or(TagError::Missing("a device's name"))?;
    let description = described(reply.string()?);
    let sample_spec = reply.sample_spec()?;
    let channel_map = reply.channel_map()?;
    reply.u32()?;
    reply.cvolume()?;
    reply.boolean()?;
    Ok(Device { index, name, description, sample_spec, channel_map })
}

/// The description `description`, or `None` for an empty one, which describes nothing.
pub(crate) fn described(description: Option<String>) -> Option<String> {
    description.filter(|description| !description.is_empty())
}

/// The name `name`, or `None` where it names no device (the module's doc).
pub(crate) fn named(name: Option<String>) -> Option<String> {
    name.filter(|name| {
        !matches!(name.as_str(), "" | "@DEFAULT_SINK@" | "@DEFAULT_SOURCE@" | "@DEFAULT_MONITOR@")
    })
}
