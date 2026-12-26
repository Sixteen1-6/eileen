//! The entry points of the fuzz targets this crate owns (BUILD.md section 4.7): `resolve_reply`
//! (what the Resolve bridge writes), `resolve_settings` (Resolve's settings file),
//! `registry_reply` (MCP registry replies for `routes_lookup`), `media_link` (a link Eileen opens
//! and the titles of its video), `npm_lock` (what npm writes while it installs an approved
//! server: its lockfile, its record of the folder and its errors), `pypi_install` (what uv writes
//! while it does) and `tool_list` (what that server writes when it is asked for its tools).
//! Each returns `Err` naming the invariant an input broke, and its seed corpus replays in
//! `it::fuzz_corpus`.

mod lock;
mod said;
mod tools;
mod uv;

use std::collections::BTreeSet;
use std::sync::OnceLock;

use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::learn::PublisherKind;
use eileen_contracts::tools::apps::ResolvePage;
use serde_json::{Map, Value};

use crate::media::{
    MAX_TITLE_CHARS, MAX_URL_BYTES, MediaHistory, shows_expected, titles_match, url_at,
    youtube_video_id,
};
use crate::resolve::bridge::methods::clip::{
    AddVersion, ApplyDrx, DeleteFusionComp, FusionComps, ImportFusionComp, LoadFusionComp,
    LoadVersion, Versions,
};
use crate::resolve::bridge::methods::render::{IsRendering, RenderStart, RenderStatus};
use crate::resolve::bridge::methods::timeline::{
    CurrentItem, ExportStill, GotoTc, Marker, MarkerAdd, Markers, OpenPage, Timeline, TimelineInfo,
};
use crate::resolve::bridge::methods::{
    Hello, LoadProject, Method, ProjectsRecent, SetTimeline, Timelines,
};
use crate::resolve::bridge::{
    Bridge, Failure, MAX_LINE_BYTES, MAX_MESSAGE_CHARS, PROTOCOL, RequestId, Step,
};
use crate::resolve::settings::{MAX_SETTINGS_BYTES, Scripting, scripting};
use crate::resolve::timecode::Ruler;
use crate::routes::registry::{MAX_PACKAGES, MAX_REPLY_BYTES, MAX_TEXT_CHARS, version_ok};
use crate::routes::search::MAX_SERVERS;
use crate::routes::{AppVendors, Namespace, RegistryReplyError, Search, VendorsError, split_name};

/// The app every registry seed is looked up for: the one whose maker the seeds test.
const APP: &str = "resolve";

/// The shipped vendors file, read once per process.
static VENDORS: OnceLock<Result<AppVendors, VendorsError>> = OnceLock::new();

/// What the Resolve bridge writes, line by line, while it always has a request to answer. A line
/// ends that request when it names it, with the error or else the result that it holds, or when
/// it is too long to be read. Any other line leaves the request be. Each method then reads the
/// result, and takes a change for done only when the result shows it, or is empty where Resolve
/// has nothing to show.
pub fn resolve_reply(data: &[u8]) -> Result<(), &'static str> {
    let mut bridge = Bridge::default();
    let nothing = bridge.started(MonoTime(0)).is_none();
    if !nothing || bridge.on_line(format!("{{\"ready\":{PROTOCOL}}}").as_bytes()) != Ok(None) {
        return Err("a bridge that is ready is not taken for one");
    }
    let (mut id, mut number) = ask(&mut bridge)?;
    for line in data.split(|byte| *byte == b'\n') {
        let too_long = line.len() > MAX_LINE_BYTES;
        let said = serde_json::from_str::<Value>(&String::from_utf8_lossy(line));
        let said = said.ok().filter(|said| said.is_object() && !too_long).unwrap_or_default();
        let field = |name: &str| said.get(name).filter(|value| !value.is_null());
        let names_it =
            field("ready").is_none() && field("id").and_then(Value::as_u64) == Some(number);
        let Ok(Some(answer)) = bridge.on_line(line) else {
            if names_it || too_long {
                return Err("an answer was passed over");
            }
            continue;
        };
        if !(names_it || too_long) || answer.id != id || answer.late {
            return Err("a line ended a request that it does not answer");
        }
        let as_said = match &answer.outcome {
            Ok(result) => field("error").is_none() && field("result") == Some(result),
            Err(Failure::Refused { message, .. }) => field("error").is_some() && short(message),
            Err(Failure::Unreadable(_)) => field("error").or_else(|| field("result")).is_none(),
            Err(_) => false,
        };
        if !as_said {
            return Err("an answer is not what its line holds");
        }
        if let Ok(result) = answer.outcome {
            each_method_reads(&result)?;
        }
        (id, number) = ask(&mut bridge)?;
    }
    Ok(())
}

/// Puts a request on its way, and gives the number that its answer has to name.
fn ask(bridge: &mut Bridge) -> Result<(RequestId, u64), &'static str> {
    let id = bridge.send(&Timelines, MonoTime(1)).map_err(|_| "a request was not taken")?;
    let Step::Write(line) = bridge.step(MonoTime(0)) else {
        return Err("a free bridge was not given its request");
    };
    let number = line.split('\t').next().and_then(|number| number.parse().ok());
    Ok((id, number.ok_or("a request has no number")?))
}

/// Whether what is kept of a message is within its cap.
fn short(message: &str) -> bool {
    message.chars().count() <= MAX_MESSAGE_CHARS
}

/// Every method reads this result, as if it were its own.
fn each_method_reads(result: &Value) -> Result<(), &'static str> {
    let own = || "eileen-j7".to_owned();
    let text = |field: &str| result.get(field).and_then(Value::as_str);
    let is_own = |field: &str| text(field) == Some("eileen-j7");
    let has_own = |field: &str| {
        let names = result.get(field).and_then(Value::as_array);
        names.is_some_and(|names| names.iter().any(|name| name == "eileen-j7"))
    };
    let marker = Marker { frame: 120, name: own(), color: "Blue".to_owned() };
    let still = ExportStill { file: own(), tc: Some("01:00:07;13".to_owned()) };
    let grade = ApplyDrx { item: own(), version: own(), file: own(), all_layers: true };
    let start = RenderStart { preset: own(), file_name: own(), overwrite: false };
    let status = RenderStatus { render_job: own() };
    let same_time = text("tc")
        .is_some_and(|tc| tc.bytes().filter(u8::is_ascii_digit).eq(b"01000713".iter().copied()));
    let same_marker = result.get("frame").and_then(Value::as_i64) == Some(120) && is_own("name");
    let begun = result.pointer("/at/rendering").and_then(Value::as_bool) == Some(true)
        || result.get("pct").and_then(Value::as_f64).is_some_and(|pct| pct >= 100.0)
        || text("error").is_some_and(|error| !error.is_empty());
    let to_own_file = text("file").is_some_and(|file| file.contains("eileen-j7"));
    let empty = result.as_object().is_some_and(Map::is_empty);
    let new_and_current = is_own("current") && !has_own("before");
    // Whether each takes the result for its own, and whether the result shows what it asked for.
    let changes = [
        (reads(&LoadProject { name: own() }, result)?, is_own("current")),
        (reads(&SetTimeline { name: own() }, result)?, is_own("current")),
        (reads(&OpenPage { page: ResolvePage::Color }, result)?, text("current") == Some("color")),
        (reads(&still, result)?, same_time),
        (reads(&MarkerAdd { marker }, result)?, same_marker && text("color") == Some("Blue")),
        (
            reads(&AddVersion { item: own(), name: own() }, result)?,
            new_and_current && !is_own("previous"),
        ),
        (reads(&LoadVersion { item: own(), name: own() }, result)?, is_own("current")),
        (
            reads(&ImportFusionComp { item: own(), file: own(), name: own() }, result)?,
            has_own("names") && !has_own("before"),
        ),
        (reads(&LoadFusionComp { item: own(), name: own() }, result)?, empty),
        (reads(&DeleteFusionComp { item: own(), name: own() }, result)?, !has_own("names")),
        (reads(&grade, result)?, new_and_current && has_own("labels")),
        (reads(&start, result)?, begun && to_own_file && text("render_job") != Some("")),
        (reads(&status, result)?, is_own("render_job")),
    ];
    // A list can stand for a map with its values in order, which no bridge of Eileen's writes.
    if !result.is_array() && changes.iter().any(|(taken, shown)| *taken && !shown) {
        return Err("a change was taken for done that the result does not show");
    }
    if let Ok(timeline) = TimelineInfo.read(Ok(result.clone())) {
        if !(1.0..=1_000.0).contains(&timeline.fps) {
            return Err("a timeline has a rate that nothing can count with");
        }
        if let Ok(ruler) = Ruler::of(&timeline) {
            each_place_leads_back(ruler, &timeline, result)?;
        }
    }
    if status.read(Ok(result.clone())).is_ok_and(|render| render.percent() > 100) {
        return Err("a render is over 100 percent");
    }
    reads(&Hello, result)?;
    reads(&ProjectsRecent, result)?;
    reads(&Timelines, result)?;
    reads(&TimelineInfo, result)?;
    reads(&GotoTc { tc: own() }, result)?;
    reads(&CurrentItem, result)?;
    reads(&Markers, result)?;
    reads(&Versions { item: own() }, result)?;
    reads(&FusionComps { item: own() }, result)?;
    reads(&IsRendering, result)?;
    Ok(())
}

/// Whatever time, timecode or frame is asked for, its place is the same one in each way of saying
/// it, and one that is asked for by a time or a timecode is on the timeline.
fn each_place_leads_back(
    ruler: Ruler,
    timeline: &Timeline,
    result: &Value,
) -> Result<(), &'static str> {
    let number = |field: &str| result.get(field);
    let time = number("offset_s").and_then(Value::as_f64).unwrap_or(930.0);
    let frame = number("frame").and_then(Value::as_i64).unwrap_or(-1);
    let tc = number("tc").and_then(Value::as_str).unwrap_or("00:15:30:00");
    let first = ruler.frame(timeline.start_frame).map_err(|_| "a timeline has no first frame")?;
    if first.from_start != 0 {
        return Err("a timeline's first frame is another one");
    }
    let (said, other) = ruler.said(time).map_or((None, None), |(said, other)| (Some(said), other));
    if other.is_some() && said == other {
        return Err("the other place that a time can mean is the same one");
    }
    let asked = [ruler.at(time).ok(), ruler.at(-time).ok(), ruler.find(tc).ok(), said, other];
    if asked.iter().flatten().any(|place| place.frame > timeline.end_frame) {
        return Err("a place past the timeline's end was taken for the one that was asked for");
    }
    let given = [ruler.shown(tc), ruler.frame(frame.unsigned_abs()), ruler.marker(frame)];
    let playhead = timeline.playhead_tc.as_deref().map(|tc| ruler.shown(tc));
    let given = given.into_iter().chain(playhead).flatten();
    for place in asked.into_iter().flatten().chain(given).chain([first]) {
        let again = [ruler.frame(place.frame), ruler.marker(place.from_start.into())];
        if again.iter().any(|again| again.as_ref() != Ok(&place)) {
            return Err("a place's frame leads to another place");
        }
        let on_it = place.frame <= timeline.end_frame;
        if on_it
            && [ruler.at(place.offset_s), ruler.find(&place.tc)]
                .iter()
                .any(|again| again.as_ref() != Ok(&place))
        {
            return Err("a place's time or timecode leads to another place");
        }
    }
    Ok(())
}

/// Whether a request takes this result for its own.
fn reads<M: Method>(request: &M, result: &Value) -> Result<bool, &'static str> {
    match request.read(Ok(result.clone())) {
        Ok(_) => Ok(true),
        Err(Failure::Unconfirmed) => Ok(false),
        Err(Failure::Unreadable(why)) if short(&why) => Ok(false),
        Err(_) => Err("a result was refused for another reason than what it holds"),
    }
}

/// The settings file Resolve writes. A line added to it must count as it would in any file: one
/// that sets External scripting decides what the file says, and one that sets something else
/// changes nothing. A file that is no text says nothing, whatever is added to it.
pub fn resolve_settings(data: &[u8]) -> Result<(), &'static str> {
    let with = |line: &str| {
        let longer = [data, b"\n", line.as_bytes(), b"\n"].concat();
        (longer.len() <= MAX_SETTINGS_BYTES).then(|| scripting(&longer))
    };
    let said = scripting(data);
    if data.contains(&0) {
        let local = with("System.Scripting.Mode = 1");
        let nothing = said == Scripting::Unknown && local.is_none_or(|now| now == said);
        return if nothing { Ok(()) } else { Err("a file that is no text says something") };
    }
    let key = b"System.Scripting.Mode";
    if said == Scripting::Local && !data.windows(key.len()).any(|bytes| bytes == key) {
        return Err("a file without the key says Local");
    }
    if with("System.Scripting.Mode = 1").is_some_and(|now| now != Scripting::Local) {
        return Err("a last line that says Local does not count");
    }
    if with("System.Scripting.Mode = 0").is_some_and(|now| now != Scripting::NotLocal) {
        return Err("a last line that says something else does not count");
    }
    let settings = with("Local.UI.Language = English");
    if settings.is_some_and(|now| now == Scripting::Unknown) {
        return Err("a file with a setting in it says nothing");
    }
    if said != Scripting::Unknown && settings.is_some_and(|now| now != said) {
        return Err("another setting changes what the file says");
    }
    Ok(())
}

/// One reply from the MCP registry, read in a lookup of Resolve, and read again as the next page
/// when it names one. A refused reply is an ordinary case that changes nothing. After an accepted
/// one, the next page must be one of the same search; every entry's id, namespace and maker flag
/// must come from the verified name alone; no entry may come twice, or before one of the maker's;
/// and everything must stay within the caps.
pub fn registry_reply(data: &[u8]) -> Result<(), &'static str> {
    let vendors = VENDORS
        .get_or_init(AppVendors::builtin)
        .as_ref()
        .map_err(|_| "the shipped app-vendors.toml does not load")?;
    let mut search = Search::new(APP, vendors).ok_or("Resolve cannot be looked up")?;
    let first = search.next_page().cloned().ok_or("a new lookup asks for no page")?;
    match (search.read_page(data), data.len() > MAX_REPLY_BYTES) {
        (Err(RegistryReplyError::TooLarge { .. }), true) => return Ok(()),
        (_, true) => return Err("a reply over the cap was read"),
        (Err(RegistryReplyError::TooLarge { .. }), false) => {
            return Err("a reply under the cap was refused as too large");
        }
        (Err(_), false) => {
            let same = search.next_page() == Some(&first) && search.finish().is_none();
            return if same { Ok(()) } else { Err("a refused reply changed the lookup") };
        }
        (Ok(()), false) => {}
    }
    if let Some(next) = search.next_page() {
        let rest = next.as_str().strip_prefix(first.as_str());
        let cursor = rest.and_then(|rest| rest.strip_prefix("&cursor=")).unwrap_or("&");
        if !cursor.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)) {
            return Err("a cursor left its place in the address");
        }
        search.read_page(data).map_err(|_| "a page was refused the second time")?;
    }
    let lookup = search.finish().ok_or("a lookup that read a page gave nothing")?;
    if lookup.output.servers.len() > MAX_SERVERS {
        return Err("a lookup returned more entries than the cap");
    }
    if !lookup.output.servers.is_sorted_by_key(|server| !server.from_app_vendor) {
        return Err("an entry came before one of the maker's");
    }
    let mut ids = BTreeSet::new();
    for server in &lookup.output.servers {
        if !ids.insert(&server.registry_id) {
            return Err("an entry came twice");
        }
        let name = server.name.get();
        let (prefix, _) = split_name(name).ok_or("an entry kept a malformed server name")?;
        let version = server
            .registry_id
            .strip_prefix(name.as_str())
            .and_then(|rest| rest.strip_prefix('@'))
            .ok_or("a registry id is not the server name and version")?;
        if !version_ok(version) {
            return Err("a registry id kept a malformed version");
        }
        let namespace =
            Namespace::parse(prefix).ok_or("an entry kept an unverifiable namespace")?;
        if server.namespace != namespace.as_str() {
            return Err("an entry's namespace is not its server name's");
        }
        if server.from_app_vendor != vendors.is_vendor(APP, &namespace)
            || (server.from_app_vendor && namespace.kind() == PublisherKind::GitHub)
        {
            return Err("from_app_vendor came from somewhere but app-vendors.toml");
        }
        let texts = [&server.status, &server.description, &server.source_url];
        if texts.iter().any(|text| text.get().chars().count() > MAX_TEXT_CHARS)
            || server.packages.len() > MAX_PACKAGES
        {
            return Err("an entry kept text or packages past the caps");
        }
    }
    serde_json::to_vec(&lookup.output).map_err(|_| "a lookup does not serialize")?;
    Ok(())
}

/// What npm wrote, read as its errors and as one `package-lock.json`, checked for the package its
/// root names. A refusal is an ordinary case. The lockfile Eileen writes for an accepted one must
/// hold what npm listed for this computer and nothing else, each package from its own address on
/// npmjs.org and with its checksum. The server must start with a script in its own folder. npm's
/// record of a whole install lists the same packages, and one without the server itself is not
/// whole.
pub fn npm_lock(data: &[u8]) -> Result<(), &'static str> {
    said::holds(data)?;
    lock::holds(data)
}

/// The name and version of an approved server on `PyPI`, and on the next lines what uv answered,
/// which is read as each of its answers. A Python and a program that Eileen chooses must be on
/// uv's list, by a name that is no option, path or address. A list of packages must be installed as
/// it was checked, and have the server and nothing but packages with checksums. Of the reasons in
/// uv's own words, the last is the one that counts.
pub fn pypi_install(data: &[u8]) -> Result<(), &'static str> {
    uv::holds(data)
}

/// What a server writes when it is asked for its tools, in the older protocols and in the newest.
/// It must mean the same whatever pieces it comes in and whatever is logged between two lines, and
/// a server that begins at last, or lists its tools at last, must be heard. Eileen may ask only so
/// often, and answer only what the server asked, and may keep only names that the server gave.
pub fn tool_list(data: &[u8]) -> Result<(), &'static str> {
    tools::holds(data)
}

/// A link, the title expected of it and the title a session showed, one a line. Only a link to
/// one of `YouTube`'s hosts may name a video, and it must open at the start asked for; titles
/// must match both ways round; and the history must offer the link only once a session showed
/// it, under a title that is safe to show.
pub fn media_link(data: &[u8]) -> Result<(), &'static str> {
    let Ok(text) = std::str::from_utf8(data) else { return Ok(()) };
    let mut lines = text.splitn(3, '\n');
    let link = lines.next().unwrap_or_default();
    let expected = lines.next().unwrap_or_default();
    let seen = lines.next().unwrap_or_default();

    let opened = url_at(link, Some(70));
    if let Some(id) = youtube_video_id(link) {
        let host = link.split(['/', '?', '#']).nth(2).unwrap_or_default().to_ascii_lowercase();
        let site = host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).unwrap_or(&host);
        if !["youtube.com", "youtube-nocookie.com", "youtu.be"].contains(&site) {
            return Err("a link to another site named a video");
        }
        if opened != format!("https://www.youtube.com/watch?v={id}&t=70s") {
            return Err("a link to a video did not open at the start asked for");
        }
    } else if opened != link {
        return Err("a link that names no video was changed");
    }
    if titles_match(expected, seen) != titles_match(seen, expected) {
        return Err("two titles match one way round only");
    }
    let paired = titles_match(expected, seen);
    if paired && !shows_expected(expected, seen) {
        return Err("a session with the title expected does not show it");
    }

    let mut history = MediaHistory::new();
    history.opened(link, "browser", Some(expected), &[], WallTime(1));
    if !history.refs(usize::MAX).is_empty() || !history.candidates().is_empty() {
        return Err("a link was offered before a session showed it");
    }
    history.seen(seen, "browser", None, WallTime(2));
    history.seen(seen, "browser", None, WallTime(3));
    let offered = history.refs(usize::MAX);
    let [entry] = offered.as_slice() else {
        return if offered.is_empty() { Ok(()) } else { Err("one title made two entries") };
    };
    let kept = !link.is_empty() && link.len() <= MAX_URL_BYTES;
    if entry.url.is_some() && !(kept && paired) {
        return Err("a link has a title that is not its own");
    }
    let video = youtube_video_id(link).is_some() || !link.to_ascii_lowercase().contains("youtu");
    if entry.url.is_none() && kept && paired && video {
        return Err("a link has no title although its own was shown");
    }
    if entry.title.is_empty()
        || entry.title.chars().count() > MAX_TITLE_CHARS
        || entry.title.chars().any(char::is_control)
    {
        return Err("a title is empty, too long or holds a control character");
    }
    Ok(())
}
