//! The methods that show where Resolve is in the current timeline and move it there, with the
//! stills and the markers.
//!
//! A clip's frames count from timecode zero, and a marker's from the first frame of its
//! timeline, as Resolve gives both.

use eileen_contracts::tools::apps::ResolvePage;
use serde::Deserialize;
use serde_json::Value;

use super::{BadArgument, Current, Method, list};
use crate::resolve::timecode::{can_drop, drops_by_first_frame};

asks! {
    /// Reads the current timeline and where its playhead is.
    TimelineInfo("timeline_info") -> Timeline;
    /// Reads the clip under the playhead.
    CurrentItem("current_item") -> Item;
    /// Lists the timeline's markers.
    Markers("markers") -> MarkerList;
}

/// What `timeline_info` gives.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "Shown")]
pub struct Timeline {
    /// Its name.
    pub name: String,
    /// Its first frame, counted from timecode zero.
    pub start_frame: u64,
    /// The frame after its last one, counted alike.
    pub end_frame: u64,
    /// The timecode of its first frame.
    pub start_tc: String,
    /// Frames per second, as Resolve rounds them: 29.97 for 30,000/1,001. From 1 to 1,000.
    pub fps: f64,
    /// Whether it counts in drop-frame timecode.
    pub drop_frame: bool,
    /// The open page, when it is one that Eileen knows.
    pub page: Option<ResolvePage>,
    /// Where the playhead is. The Media and Fusion pages do not say.
    pub playhead_tc: Option<String>,
}

/// The result of `timeline_info`, with Resolve's settings as it gives them.
#[derive(Deserialize)]
struct Shown {
    timeline: String,
    start_frame: u64,
    end_frame: u64,
    start_tc: String,
    /// `timelineFrameRate`: a number, or a text such as `29.97 DF`.
    fps: Value,
    /// `timelineDropFrameTimecode`: `0` or `1`, as a text.
    drop_frame: Option<Value>,
    page: Option<Value>,
    playhead_tc: Option<String>,
}

impl TryFrom<Shown> for Timeline {
    type Error = &'static str;

    fn try_from(shown: Shown) -> Result<Self, Self::Error> {
        let (fps, drops) = rate(&shown.fps).ok_or("the frame rate cannot be read")?;
        // Where Resolve says it depends on its version. The setting is the least sure of them: a
        // project at 24 or 30 frames a second can have it too, and it means nothing there.
        let set = shown.drop_frame.is_some_and(|set| set == true || set == 1 || set == "1");
        let said = drops || set && fps.fract() > 0.0;
        let by_first_frame = drops_by_first_frame(fps, &shown.start_tc, shown.start_frame);
        let drops = shown.start_tc.contains(';') || by_first_frame.unwrap_or(said);
        Ok(Self {
            name: shown.timeline,
            start_frame: shown.start_frame,
            end_frame: shown.end_frame,
            start_tc: shown.start_tc,
            fps,
            drop_frame: drops && can_drop(fps),
            page: shown.page.and_then(|page| serde_json::from_value(page).ok()),
            playhead_tc: shown.playhead_tc,
        })
    }
}

/// A frame rate, and whether it says drop frame.
fn rate(setting: &Value) -> Option<(f64, bool)> {
    let (rate, drops) = match setting.as_str().map(str::trim) {
        Some(text) => {
            let number = text.trim_end_matches(|c: char| !c.is_ascii_digit());
            let unit = text.strip_prefix(number).unwrap_or_default();
            (number.replace(',', ".").parse().ok()?, unit.trim() == "DF")
        }
        None => (setting.as_f64()?, false),
    };
    (1.0..=1_000.0).contains(&rate).then_some((rate, drops))
}

/// Opens a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenPage {
    /// Which one.
    pub page: ResolvePage,
}

impl Method for OpenPage {
    const NAME: &'static str = "open_page";
    type Reply = Current;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![page_name(self.page).to_owned()])
    }

    fn is_so(&self, reply: &Current) -> bool {
        reply.current == page_name(self.page)
    }
}

/// Where the playhead is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Playhead {
    /// Its timecode.
    pub tc: String,
}

/// Moves the playhead. Where it landed is in the reply, and the caller says how far off is fine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GotoTc {
    /// The timecode, not before the timeline's first.
    pub tc: String,
}

impl Method for GotoTc {
    const NAME: &'static str = "goto_tc";
    type Reply = Playhead;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        Ok(vec![timecode(&self.tc)?])
    }
}

/// Writes the frame under the playhead to a file. The reply shows which frame it was, and the
/// caller looks whether the file is there.
///
/// `export_stills` is no method: one export after another has the bridge free in between, so that
/// "stop" ends a long series, and every still has a time limit of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportStill {
    /// The file, in the job's temp folder. Its extension says the format.
    pub file: String,
    /// Where to move the playhead first.
    pub tc: Option<String>,
}

impl Method for ExportStill {
    const NAME: &'static str = "export_still";
    type Reply = Playhead;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        let mut args = vec![self.file.clone()];
        if let Some(tc) = &self.tc {
            args.push(timecode(tc)?);
        }
        Ok(args)
    }

    /// A playhead that is somewhere else by then, as while Resolve plays, was on another frame.
    fn is_so(&self, reply: &Playhead) -> bool {
        self.tc.as_ref().is_none_or(|tc| digits(tc).eq(digits(&reply.tc)))
    }
}

/// A clip on the timeline.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Item {
    /// `GetUniqueId`, which no other clip has.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its first frame, counted from timecode zero like [`Timeline::start_frame`].
    pub start_frame: u64,
    /// The frame after its last.
    pub end_frame: u64,
}

/// What `markers` gives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MarkerList {
    /// All of them, in no order.
    #[serde(deserialize_with = "list")]
    pub markers: Vec<Marker>,
}

/// A marker on the timeline.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Marker {
    /// Its frame, counted from the timeline's first. Resolve keeps ones that lie outside it.
    pub frame: i64,
    /// Its name, which may be empty.
    #[serde(default)]
    pub name: String,
    /// Its colour, as Resolve names it.
    pub color: String,
}

/// Adds a marker. Resolve refuses a frame that has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerAdd {
    /// The marker.
    pub marker: Marker,
}

impl Method for MarkerAdd {
    const NAME: &'static str = "marker_add";
    type Reply = Marker;

    fn args(&self) -> Result<Vec<String>, BadArgument> {
        let Marker { frame, name, color } = &self.marker;
        let mut args = vec![frame.to_string(), color.clone()];
        // An argument cannot be empty, so a marker without a name goes without it.
        args.extend((!name.is_empty()).then(|| name.clone()));
        Ok(args)
    }

    fn is_so(&self, reply: &Marker) -> bool {
        *reply == self.marker
    }
}

/// A page, as Resolve names it.
const fn page_name(page: ResolvePage) -> &'static str {
    match page {
        ResolvePage::Media => "media",
        ResolvePage::Cut => "cut",
        ResolvePage::Edit => "edit",
        ResolvePage::Fusion => "fusion",
        ResolvePage::Color => "color",
        ResolvePage::Fairlight => "fairlight",
        ResolvePage::Deliver => "deliver",
    }
}

/// A timecode that Resolve reads.
fn timecode(tc: &str) -> Result<String, BadArgument> {
    let shape = |(at, byte): (usize, u8)| match at {
        2 | 5 => byte == b':',
        8 => byte == b':' || byte == b';',
        _ => byte.is_ascii_digit(),
    };
    // Rates above 100 frames a second count them in three digits.
    let fits = matches!(tc.len(), 11 | 12) && tc.bytes().enumerate().all(shape);
    if fits { Ok(tc.to_owned()) } else { Err(BadArgument::Timecode) }
}

/// What a timecode says, whichever way it marks drop frame.
fn digits(tc: &str) -> impl Iterator<Item = u8> {
    tc.bytes().filter(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests;
