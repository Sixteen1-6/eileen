use eileen_contracts::tools::apps::ResolvePage;
use serde_json::{Value, json};

use super::{
    CurrentItem, ExportStill, GotoTc, Item, Marker, MarkerAdd, MarkerList, Markers, OpenPage,
    Playhead, Timeline, TimelineInfo,
};
use crate::resolve::bridge::Failure;
use crate::resolve::bridge::methods::tests::{assert_sent, read, sent};
use crate::resolve::bridge::methods::{BadArgument, Current, line};

fn goto(tc: &str) -> GotoTc {
    GotoTc { tc: tc.to_owned() }
}

fn still(tc: Option<&str>) -> ExportStill {
    ExportStill { file: r"C:\jobs\j7\tmp\s0.png".to_owned(), tc: tc.map(str::to_owned) }
}

fn marker(name: &str) -> Marker {
    Marker { frame: 120, name: name.to_owned(), color: "Blue".to_owned() }
}

/// What `timeline_info` gives for a timeline, with some of it changed.
fn info(changed: &[(&str, Value)]) -> Value {
    let mut info = json!({
        "timeline": "Party", "start_frame": 86_400, "end_frame": 144_000, "fps": 24,
        "start_tc": "01:00:00:00",
        "drop_frame": "0", "page": "color", "playhead_tc": "01:15:30:00", "new": "ignored",
    });
    for (field, value) in changed {
        info[*field] = value.clone();
    }
    info
}

#[test]
fn each_request_is_one_line_with_a_time_limit() {
    assert_sent(&[
        (sent(&TimelineInfo), ("timeline_info", 10)),
        (sent(&OpenPage { page: ResolvePage::Edit }), ("open_page\tedit", 10)),
        (sent(&goto("01:15:30:00")), ("goto_tc\t01:15:30:00", 10)),
        (sent(&goto("01:15:30;02")), ("goto_tc\t01:15:30;02", 10)),
        (sent(&goto("01:15:30:119")), ("goto_tc\t01:15:30:119", 10)),
        (sent(&still(None)), ("export_still\tC:\\jobs\\j7\\tmp\\s0.png", 10)),
        (
            sent(&still(Some("01:00:00:04"))),
            ("export_still\tC:\\jobs\\j7\\tmp\\s0.png\t01:00:00:04", 10),
        ),
        (sent(&CurrentItem), ("current_item", 10)),
        (sent(&Markers), ("markers", 10)),
        (
            sent(&MarkerAdd { marker: marker("look here") }),
            ("marker_add\t120\tBlue\tlook here", 10),
        ),
        (sent(&MarkerAdd { marker: marker("") }), ("marker_add\t120\tBlue", 10)),
    ]);
}

#[test]
fn what_is_no_timecode_is_not_sent_as_one() {
    let not_timecodes = [
        "",
        "15:30",
        "1:15:30:00",
        "01:15:30.00",
        "01;15:30:00",
        "01:15;30:00",
        "01:15:30:0",
        "01:15:30:0000",
        "01:15:3a:00",
        "01:15:30:00\n",
    ];
    for tc in not_timecodes {
        assert_eq!(line(&goto(tc)), Err(BadArgument::Timecode), "{tc:?}");
        assert_eq!(line(&still(Some(tc))), Err(BadArgument::Timecode), "{tc:?}");
    }
}

#[test]
fn a_timeline_is_read() {
    let timeline = Timeline {
        name: "Party".to_owned(),
        start_frame: 86_400,
        end_frame: 144_000,
        start_tc: "01:00:00:00".to_owned(),
        fps: 24.0,
        drop_frame: false,
        page: Some(ResolvePage::Color),
        playhead_tc: Some("01:15:30:00".to_owned()),
    };
    assert_eq!(read(&TimelineInfo, info(&[])), Ok(timeline.clone()));

    // On the Media and Fusion pages there is no playhead, and Resolve 21 has a page more.
    for unknown in [json!(null), json!("photo"), json!(7)] {
        let shown = info(&[("page", unknown), ("playhead_tc", json!(null))]);
        let without = Timeline { page: None, playhead_tc: None, ..timeline.clone() };
        assert_eq!(read(&TimelineInfo, shown), Ok(without));
    }
}

#[test]
fn drop_frame_is_known_whichever_way_resolve_says_it() {
    // At one hour the count of the first frame can say it. At zero it says nothing.
    let (hour, zero) = ("01:00:00:00", "00:00:00:00");
    let cases = [
        // The rate, the setting, the first timecode and frame, and what they say together.
        (json!("29.97 DF"), json!("0"), zero, 0, 29.97, true),
        (json!("119.88 DF"), json!(null), zero, 0, 119.88, true),
        (json!(29.97), json!(null), "00:00:00;00", 0, 29.97, true),
        (json!("29.97"), json!("0"), hour, 107_892, 29.97, true),
        (json!("59.94"), json!(null), hour, 215_784, 59.94, true),
        (json!("29.97"), json!("1"), zero, 0, 29.97, true),
        (json!(29.97), json!(1), zero, 0, 29.97, true),
        (json!(29.97), json!(true), zero, 0, 29.97, true),
        (json!("29.97"), json!("0"), zero, 0, 29.97, false),
        (json!(29.97), json!(null), zero, 0, 29.97, false),
        (json!(" 29,97 fps "), json!(false), zero, 0, 29.97, false),
        (json!("30"), json!(0), hour, 108_000, 30.0, false),
        // How Resolve counts the first frame there was never measured, so it is no sign against it.
        (json!("29.97"), json!("1"), hour, 108_000, 29.97, true),
        (json!("29.97 DF"), json!("0"), hour, 108_000, 29.97, true),
        // Drop-frame timecode has no 00:01:00:00.
        (json!("29.97"), json!("1"), "00:01:00:00", 1_800, 29.97, false),
        (json!("29.97"), json!("0"), "00:01:00;00", 1_800, 29.97, true),
        // At other rates the setting means nothing, and there is no such timecode at 24 or 25.
        (json!("30"), json!("1"), zero, 0, 30.0, false),
        (json!("30 DF"), json!("0"), zero, 0, 30.0, true),
        (json!("23.976"), json!("1"), hour, 86_400, 23.976, false),
        (json!(25), json!("1"), "01:00:00;00", 90_000, 25.0, false),
    ];
    for (rate, setting, start_tc, start_frame, fps, drop_frame) in cases {
        let shown = [
            ("fps", rate),
            ("drop_frame", setting),
            ("start_tc", json!(start_tc)),
            ("start_frame", json!(start_frame)),
        ];
        let timeline = read(&TimelineInfo, info(&shown)).unwrap();
        assert_eq!((timeline.fps, timeline.drop_frame), (fps, drop_frame), "{shown:?}");
    }
}

#[test]
fn a_rate_that_nothing_can_count_with_is_unreadable() {
    let rates = [
        json!(null),
        json!(""),
        json!("DF"),
        json!("NaN"),
        json!("-24"),
        json!("30000/1001"),
        json!([24]),
        json!(0),
        json!(0.9),
        json!(1_001),
        json!("1e99"),
    ];
    for rate in rates {
        let read = read(&TimelineInfo, info(&[("fps", rate.clone())]));
        assert!(matches!(read, Err(Failure::Unreadable(_))), "{rate}: {read:?}");
    }
    for rate in [1, 1_000] {
        assert!(read(&TimelineInfo, info(&[("fps", json!(rate))])).is_ok(), "{rate}");
    }
}

#[test]
fn a_page_counts_as_open_only_when_resolve_shows_it() {
    let pages = [
        (ResolvePage::Media, "media"),
        (ResolvePage::Cut, "cut"),
        (ResolvePage::Edit, "edit"),
        (ResolvePage::Fusion, "fusion"),
        (ResolvePage::Color, "color"),
        (ResolvePage::Fairlight, "fairlight"),
        (ResolvePage::Deliver, "deliver"),
    ];
    for (page, name) in pages {
        let open = OpenPage { page };
        let shown = Current { current: name.to_owned() };
        assert_eq!(read(&open, json!({ "current": name })), Ok(shown));
        assert_eq!(read(&open, json!({ "current": "photo" })), Err(Failure::Unconfirmed));
    }
}

#[test]
fn a_still_of_another_frame_is_not_taken() {
    let at = |tc: &str| json!({ "tc": tc });
    let reached = |tc: &str| Ok(Playhead { tc: tc.to_owned() });
    assert_eq!(read(&still(None), at("01:00:07:13")), reached("01:00:07:13"));
    let asked = still(Some("01:00:07;13"));
    assert_eq!(read(&asked, at("01:00:07;13")), reached("01:00:07;13"));
    assert_eq!(read(&asked, at("01:00:07:13")), reached("01:00:07:13"), "the same time");
    for other in ["01:00:07;14", "01:00:07;1", ""] {
        assert_eq!(read(&asked, at(other)), Err(Failure::Unconfirmed), "{other}");
    }
    // A move of the playhead that lands elsewhere is for the caller to judge.
    assert_eq!(read(&goto("01:00:07:13"), at("01:00:07:12")), reached("01:00:07:12"));
}

#[test]
fn a_clip_and_the_markers_are_read() {
    let clip = |start: Value| json!({ "id": "5f2c-01", "name": "A001.mov", "start_frame": start, "end_frame": 86_640 });
    let item = Item {
        id: "5f2c-01".to_owned(),
        name: "A001.mov".to_owned(),
        start_frame: 86_400,
        end_frame: 86_640,
    };
    assert_eq!(read(&CurrentItem, clip(json!(86_400))), Ok(item));
    for start in [json!(-1), json!(0.5)] {
        let read = read(&CurrentItem, clip(start));
        assert!(matches!(read, Err(Failure::Unreadable(_))), "{read:?}");
    }

    let two = json!({ "markers": [
        { "frame": 120, "name": "look here", "color": "Blue" },
        { "frame": -120, "color": "Blue", "note": "ignored" },
    ] });
    let outside = Marker { frame: -120, ..marker("") };
    let markers = vec![marker("look here"), outside];
    assert_eq!(read(&Markers, two), Ok(MarkerList { markers }));
    let none = MarkerList { markers: Vec::new() };
    assert_eq!(read(&Markers, json!({ "markers": {} })), Ok(none), "as Lua may write no markers");
}

#[test]
fn a_marker_counts_only_when_resolve_shows_it_as_asked() {
    let shown = |frame: i64, name: &str, color: &str| json!({ "frame": frame, "name": name, "color": color });
    let add = MarkerAdd { marker: marker("look here") };
    assert_eq!(read(&add, shown(120, "look here", "Blue")), Ok(marker("look here")));
    for other in [
        shown(121, "look here", "Blue"),
        shown(120, "look", "Blue"),
        shown(120, "look here", "Red"),
    ] {
        assert_eq!(read(&add, other), Err(Failure::Unconfirmed));
    }
    let unnamed = json!({ "frame": 120, "color": "Blue" });
    assert_eq!(read(&MarkerAdd { marker: marker("") }, unnamed), Ok(marker("")));
}
