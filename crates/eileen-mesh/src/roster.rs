//! What a computer keeps about Mesh: who it is, its secret key, and the computers it is paired
//! with (decision D96, BUILD.md section 6.13, stage S1). It is one small file, whose bytes this
//! module reads and writes; the caller stores them where only this user can read them, whole or
//! not at all (`eileen_supervisor::ipc::write_user_only`).
//!
//! A machine is its random id and owns keys, each stored with its type, so that a key or an
//! algorithm can change without pairing again. A key of a type this build does not know, and a
//! computer that has only such keys, stay in the file as they are and are not dialled.
//!
//! Pairing gives a key and no id: a pairing line carries no message. The id comes with the first
//! greeting over a link that key made, and is held to that key from then on ([`Roster::met`]).
//!
//! One computer gives orders to another only where that other one says so: on the computer that
//! joined, the one it joined is its home ([`Paired::home`]), and it dials it where it is reached
//! ([`Paired::reach`]). It is this computer's own note, so no peer can claim it.
//!
//! A file that does not read is an error and never replaced by a new one, since that would lose
//! every pairing without a word. One of a later format is not written over (decision D102).
//!
//! # Prior art
//!
//! Read on 2026-12-23: Tailscale `types/key` (71dd0c8), which writes a key's type into its text,
//! and rust-libp2p `identity` (d1d9a59), whose keys carry a type beside their bytes. Both refuse a
//! type they do not know; here it is kept, so that an older Eileen does not lose what a newer
//! one stored.

#[cfg(test)]
mod tests;

use std::fmt;

use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::link::{KEY_BYTES, LinkError, MAX_PEERS, MachineKeys, PublicKey};
use crate::node::MachineId;

/// The format this build writes.
pub const FORMAT: u64 = 1;
/// The largest file read.
pub const MAX_FILE_BYTES: usize = 256 * 1024;
/// The longest name of a computer that is kept, in bytes.
pub const MAX_LABEL_BYTES: usize = 128;
/// The most places kept to reach a computer at.
pub const MAX_REACH: usize = 8;
/// The longest of them, in bytes: a DNS name and a port.
pub const MAX_REACH_BYTES: usize = 262;

/// The one type of key link version 1 uses.
const X25519: &str = "x25519";

/// Why a roster was not read, or not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RosterError {
    /// A later Eileen wrote it. Leave the file alone.
    #[error("a newer Eileen wrote this computer's Mesh file, in format {0}")]
    Later(u64),
    /// It is not a roster, or part of it is missing. Leave the file alone.
    #[error("this computer's Mesh file is damaged: {0}")]
    Damaged(&'static str),
    /// [`MAX_PEERS`] computers are paired, all a listener tries.
    #[error("{MAX_PEERS} computers are paired already; remove one first")]
    Full,
    /// The key is this computer's own.
    #[error("a computer cannot pair with itself")]
    Itself,
    /// No paired computer has this key.
    #[error("no paired computer has this key")]
    Unknown,
    /// What was given to dial is not `host:port`.
    #[error("where to dial a computer is written host:port")]
    NoPlace,
    /// The id a computer gives is another's, or is not the one it gave before.
    #[error("the computer says it is another one")]
    WrongMachine,
}

/// A stored key: its type, and its bytes in hex or however a later release writes them.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    kind: String,
    text: String,
}

/// A computer this one is paired with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    machine: Option<MachineId>,
    label: String,
    home: bool,
    reach: Vec<String>,
    keys: Vec<Key>,
}

impl Paired {
    /// Its id, once it has greeted over a link.
    #[must_use]
    pub const fn machine(&self) -> Option<&MachineId> {
        self.machine.as_ref()
    }

    /// What this computer's person calls it.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Whether this computer takes orders from it: list, start and stop agents here.
    #[must_use]
    pub const fn home(&self) -> bool {
        self.home
    }

    /// Where to dial it, as `host:port`. Empty for a computer that dials this one.
    #[must_use]
    pub fn reach(&self) -> &[String] {
        &self.reach
    }

    /// The key to dial it with, if it has one this build can use.
    #[must_use]
    pub fn key(&self) -> Option<PublicKey> {
        self.keys.iter().find_map(Key::public)
    }

    fn has(&self, key: PublicKey) -> bool {
        self.keys.iter().any(|stored| stored.public() == Some(key))
    }
}

/// This computer, and those it is paired with.
#[derive(Debug)]
pub struct Roster {
    machine: MachineId,
    keys: MachineKeys,
    secret: Key,
    /// Secrets of other types, which a later release added.
    others: Vec<Key>,
    paired: Vec<Paired>,
}

impl Roster {
    /// A computer that has never used Mesh, from bytes of the OS's generator.
    pub fn new(machine: [u8; 16], secret: [u8; KEY_BYTES]) -> Result<Self, LinkError> {
        Ok(Self {
            machine: MachineId::from_random(machine),
            keys: MachineKeys::from_secret(secret)?,
            secret: Key { kind: X25519.to_owned(), text: hex(&secret) },
            others: Vec::new(),
            paired: Vec::new(),
        })
    }

    /// This computer's id.
    #[must_use]
    pub const fn machine(&self) -> &MachineId {
        &self.machine
    }

    /// This computer's keys, for a link.
    #[must_use]
    pub const fn keys(&self) -> &MachineKeys {
        &self.keys
    }

    /// The computers it is paired with, in the order they paired.
    #[must_use]
    pub fn paired(&self) -> &[Paired] {
        &self.paired
    }

    /// Every key a listener answers to ([`crate::link::Line::accept_link`]).
    #[must_use]
    pub fn pinned(&self) -> Vec<PublicKey> {
        self.paired.iter().flat_map(|peer| peer.keys.iter().filter_map(Key::public)).collect()
    }

    /// The computer that `key` is pinned for.
    #[must_use]
    pub fn find(&self, key: PublicKey) -> Option<&Paired> {
        self.paired.iter().find(|peer| peer.has(key))
    }

    /// A second one, to change and save before it takes this one's place.
    pub(crate) fn copy(&self) -> Self {
        Self {
            machine: self.machine.clone(),
            keys: self.keys.copy(),
            secret: self.secret.clone(),
            others: self.others.clone(),
            paired: self.paired.clone(),
        }
    }

    /// Pins the key a pairing gave ([`crate::link::Event::Paired`]). `home` is where to dial it
    /// when this computer joined it and takes its orders, and `None` when it joined this one.
    /// Pairing again with a computer that is here changes both and keeps its id.
    pub fn pair(
        &mut self,
        key: PublicKey,
        label: &str,
        home: Option<&str>,
    ) -> Result<(), RosterError> {
        if key == self.keys.public() {
            return Err(RosterError::Itself);
        }
        if home.is_some_and(|place| !is_place(place)) {
            return Err(RosterError::NoPlace);
        }
        let label = cut(label);
        let reach: Vec<_> = home.map(str::to_owned).into_iter().collect();
        if let Some(peer) = self.paired.iter_mut().find(|peer| peer.has(key)) {
            (peer.label, peer.home, peer.reach) = (label, home.is_some(), reach);
            return Ok(());
        }
        // Counted in keys, since a listener tries that many.
        if self.pinned().len() >= MAX_PEERS || self.paired.len() >= MAX_PEERS {
            return Err(RosterError::Full);
        }
        let key = Key { kind: X25519.to_owned(), text: hex(key.as_bytes()) };
        let home = home.is_some();
        self.paired.push(Paired { machine: None, label, home, reach, keys: vec![key] });
        Ok(())
    }

    /// Holds the computer that `key` is pinned for to the id it greeted with, from the first
    /// greeting on. True when that is new and the file is to be written.
    pub fn met(&mut self, key: PublicKey, machine: &MachineId) -> Result<bool, RosterError> {
        let taken = *machine == self.machine
            || self.paired.iter().any(|peer| !peer.has(key) && peer.machine() == Some(machine));
        let peer = self.paired.iter_mut().find(|peer| peer.has(key));
        let peer = peer.ok_or(RosterError::Unknown)?;
        match &peer.machine {
            Some(known) if known == machine => Ok(false),
            None if !taken => {
                peer.machine = Some(machine.clone());
                Ok(true)
            }
            Some(_) | None => Err(RosterError::WrongMachine),
        }
    }

    /// Forgets the computer that `key` is pinned for, with all its keys. Close its line too.
    pub fn forget(&mut self, key: PublicKey) -> Result<Paired, RosterError> {
        let at = self.paired.iter().position(|peer| peer.has(key)).ok_or(RosterError::Unknown)?;
        Ok(self.paired.remove(at))
    }

    /// Reads the file.
    pub fn read(bytes: &[u8]) -> Result<Self, RosterError> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(RosterError::Damaged("it is too large"));
        }
        let Ok(Value::Object(file)) = serde_json::from_slice(bytes) else {
            return Err(RosterError::Damaged("it is not a JSON object"));
        };
        match file.get("format").and_then(Value::as_u64) {
            Some(FORMAT) => {}
            Some(later) if later > FORMAT => return Err(RosterError::Later(later)),
            Some(_) | None => return Err(RosterError::Damaged("it has no format")),
        }
        let machine = id(&file)?.ok_or(RosterError::Damaged("this computer has no id"))?;
        let (mut own, others): (Vec<_>, Vec<_>) =
            keys(&file, "secret")?.into_iter().partition(|key| key.kind == X25519);
        let secret = own.pop().ok_or(RosterError::Damaged("this computer has no key"))?;
        let bytes = secret.bytes().ok_or(RosterError::Damaged("this computer's key is cut"))?;
        let keys = MachineKeys::from_secret(bytes)
            .map_err(|_| RosterError::Damaged("this computer's key does not work"))?;
        if !own.is_empty() {
            return Err(RosterError::Damaged("this computer has two keys of one type"));
        }
        let paired = list(&file, "paired")?.iter().map(paired).collect::<Result<Vec<_>, _>>()?;
        let roster = Self { machine, keys, secret, others, paired };
        roster.check()?;
        Ok(roster)
    }

    /// No key and no id stands for two computers.
    fn check(&self) -> Result<(), RosterError> {
        let mut pins = self.pinned();
        pins.push(self.keys.public());
        let mut ids: Vec<_> = self.paired.iter().filter_map(Paired::machine).collect();
        ids.push(&self.machine);
        let (all_pins, all_ids) = (pins.len(), ids.len());
        pins.sort_unstable();
        pins.dedup();
        ids.sort_unstable();
        ids.dedup();
        if (pins.len(), ids.len()) == (all_pins, all_ids) {
            Ok(())
        } else {
            Err(RosterError::Damaged("two computers share a key or an id"))
        }
    }

    /// The file's bytes, this computer's secret among them.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let own = std::iter::once(&self.secret).chain(&self.others);
        let file = json!({
            "format": FORMAT,
            "machine": self.machine.as_str(),
            "keys": own.map(|key| key.json("secret")).collect::<Vec<_>>(),
            "paired": self.paired.iter().map(|peer| json!({
                "machine": peer.machine().map(MachineId::as_str),
                "label": peer.label,
                "home": peer.home,
                "reach": peer.reach,
                "keys": peer.keys.iter().map(|key| key.json("public")).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        format!("{file:#}\n").into_bytes()
    }
}

impl Key {
    fn bytes(&self) -> Option<[u8; KEY_BYTES]> {
        let digits = self.text.as_bytes();
        let mut out = [0; KEY_BYTES];
        let (pairs, rest) = digits.as_chunks::<2>();
        if pairs.len() != KEY_BYTES || !rest.is_empty() {
            return None;
        }
        for (slot, [high, low]) in out.iter_mut().zip(pairs) {
            let digit = |byte: u8| char::from(byte).to_digit(16).and_then(|d| u8::try_from(d).ok());
            *slot = digit(*high)? << 4 | digit(*low)?;
        }
        Some(out)
    }

    /// The key a link can use, if it is one.
    fn public(&self) -> Option<PublicKey> {
        let bytes = if self.kind == X25519 { self.bytes() } else { None };
        bytes.map(PublicKey::from_bytes)
    }

    fn json(&self, half: &str) -> Value {
        json!({"type": self.kind, half: self.text})
    }
}

/// Shows no key, since it may be a secret.
impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({}, ..)", self.kind)
    }
}

fn paired(peer: &Value) -> Result<Paired, RosterError> {
    let peer = peer.as_object().ok_or(RosterError::Damaged("a paired computer is no object"))?;
    let keys = keys(peer, "public")?;
    if keys.iter().any(|key| key.kind == X25519 && key.public().is_none()) {
        return Err(RosterError::Damaged("a paired computer's key is cut"));
    }
    let label = cut(peer.get("label").and_then(Value::as_str).unwrap_or_default());
    // Orders are taken only where the file plainly says so.
    let home = peer.get("home") == Some(&Value::Bool(true));
    let reach = peer.get("reach").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let reach = reach.iter().filter_map(Value::as_str).filter(|place| is_place(place));
    let reach = reach.take(MAX_REACH).map(str::to_owned).collect();
    Ok(Paired { machine: id(peer)?, label, home, reach, keys })
}

/// Whether `place` is a `host:port` to dial. The host may be a name or an address.
fn is_place(place: &str) -> bool {
    let port = |port: &str| port.parse::<u16>().is_ok_and(|port| port > 0);
    let printable = |host: &str| !host.is_empty() && host.bytes().all(|b| b.is_ascii_graphic());
    place.len() <= MAX_REACH_BYTES
        && place.rsplit_once(':').is_some_and(|(host, end)| printable(host) && port(end))
}

/// The id under `machine`. Missing and null are none; anything else must be one.
fn id(object: &Map<String, Value>) -> Result<Option<MachineId>, RosterError> {
    match object.get("machine") {
        None | Some(Value::Null) => Ok(None),
        Some(id) => id
            .as_str()
            .and_then(MachineId::parse)
            .map(Some)
            .ok_or(RosterError::Damaged("a computer's id is not one")),
    }
}

fn keys(object: &Map<String, Value>, half: &str) -> Result<Vec<Key>, RosterError> {
    let read = |key: &Value| {
        let text = |name| key.get(name).and_then(Value::as_str).map(str::to_owned);
        Some(Key { kind: text("type")?, text: text(half)? })
    };
    list(object, "keys")?
        .iter()
        .map(|key| read(key).ok_or(RosterError::Damaged("a key has no type or no bytes")))
        .collect()
}

fn list<'a>(object: &'a Map<String, Value>, name: &str) -> Result<&'a [Value], RosterError> {
    let list = object.get(name).and_then(Value::as_array);
    list.map(Vec::as_slice).ok_or(RosterError::Damaged("a list is missing"))
}

fn hex(bytes: &[u8; KEY_BYTES]) -> String {
    let digits = bytes.iter().flat_map(|byte| [byte >> 4, byte & 0xf]);
    digits.filter_map(|digit| char::from_digit(digit.into(), 16)).collect()
}

/// `label` up to [`MAX_LABEL_BYTES`], with no control characters.
fn cut(label: &str) -> String {
    let label: String = label.chars().filter(|c| !c.is_control()).collect();
    label.get(..label.floor_char_boundary(MAX_LABEL_BYTES)).unwrap_or_default().to_owned()
}
