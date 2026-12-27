//! Which of several that read alike an element is.

use super::*;

#[test]
fn rows_that_only_a_time_tells_apart_are_told_apart_by_it() {
    let slots = |first: &str, second: &str| {
        let row = |id: i32, time: &str| {
            format!(" {id} Group\n  {} Text {time}\n  {} Button Choose", id + 1, id + 2)
        };
        format!("1 Window Dentist\n{}\n{}", row(10, first), row(20, second))
    };
    let then = slots("10:00", "10:10");
    assert_eq!(why(&then, 12, &slots("10:10", "10:20")), CHANGED, "the first is taken");
    assert_eq!(why(&then, 12, &slots("9:50", "10:00")), Ok(22));
    for row in ["Group", "ListItem"] {
        let other = |first: &str| slots(first, "Ana").replace("Group", row);
        assert_eq!(why(&other("10:00"), 12, &other("10:10")), CHANGED, "what the {row} is called");
        // The time is not what the row is called.
        let of = |first: &str, second: &str, [one, other]: [&str; 2]| {
            let slots = slots(first, second).replace("Group", row);
            let named = slots.replace("  11 Text", &format!("  13 Text {one}\n  11 Text"));
            named.replace("  21 Text", &format!("  23 Text {other}\n  21 Text"))
        };
        let then = of("10:00", "10:10", ["Ana", "Ana"]);
        assert_eq!(why(&then, 12, &then), Ok(12));
        assert_eq!(why(&then, 12, &of("10:10", "10:20", ["Ana", "Ana"])), CHANGED, "{row}");
        // The buttons beside it do not tell it from the others.
        let mute = |slots: &str, id: i32| {
            slots.replacen(&format!("{id} Button"), &format!("{id}0 Button Mute\n  {id} Button"), 1)
        };
        let both = mute(&mute(&then, 12), 22);
        assert_eq!(why(&both, 12, &both.replacen("Mute", "Unmute", 1)), Ok(12), "{row}");
        // An item has to keep a neighbour as well.
        let moved = if row == "Group" { Ok(22) } else { CHANGED };
        assert_eq!(why(&then, 12, &of("9:50", "10:00", ["Ana", "Ana"])), moved, "{row}");
        let films = |first: &str, second: &str| of(first, second, ["Film", "Song"]);
        assert_eq!(why(&films("41%", "12%"), 12, &films("43%", "13%")), Ok(12), "{row}");
        // It is the name of the row itself.
        let named = |first: &str, second: &str| {
            let slots =
                slots("x", "y").replace("11 Text x", "11 Edit").replace("21 Text y", "21 Edit");
            let slots = slots.replace(" 10 Group", &format!(" 10 {row} {first}"));
            slots.replace(" 20 Group", &format!(" 20 {row} {second}"))
        };
        let then = named("10:00", "10:10");
        assert_eq!(why(&then, 12, &then), Ok(12));
        assert_eq!(why(&then, 12, &named("10:10", "10:20")), CHANGED, "{row}");
        assert_eq!(why(&then, 12, &named("9:50", "10:00")), moved, "{row}");
    }
    // It is what one that stands alone is called, or what holds it.
    for (line, expected) in [
        ("Text Ana\n 3 Button Book {}", CHANGED),
        ("ListItem {}\n  3 Button Open", CHANGED),
        ("Group {}\n  3 Button Open", Ok(3)),
        ("Group {}\n  3 Button Delete", CHANGED),
    ] {
        let one = |time: &str| format!("1 Window Dentist\n 2 {}", line.replace("{}", time));
        assert_eq!(why(&one("10:00"), 3, &one("10:10")), expected, "{line}");
    }
}

#[test]
fn a_row_that_was_alone_is_not_taken_for_a_new_one() {
    // The app gives the new first row the elements of the old one.
    let row = |id: i32, file: &str| format!("  {} Text {file}\n  {} Button Open", id + 1, id + 2);
    let flat = |rows: &[&str]| {
        let rows = lines((1..).zip(rows), |(at, file)| row(at * 10, file));
        format!("1 Window Files\n 2 List Documents\n{rows}")
    };
    assert_eq!(why(&flat(&["Aims"]), 12, &flat(&["Budget"])), CHANGED);
    assert_eq!(why(&flat(&["Aims"]), 12, &flat(&["Budget", "Aims"])), Ok(22));
    let after = |rows: &[&str]| {
        let rows = lines((1..).zip(rows), |(at, file)| {
            format!("  {} Button Open\n  {} Text {file}", at * 10 + 1, at * 10 + 2)
        });
        format!("1 Window Files\n 2 List Documents\n{rows}")
    };
    assert_eq!(why(&after(&["Aims"]), 11, &after(&["Budget", "Aims"])), Ok(21));

    // Nothing says that this is a row. What deletes goes with the whole window, and anything new
    // in it is new to one that was built anew.
    let far = |rows: &[&str]| {
        let rows = lines((1..).zip(rows), |(at, file)| {
            let more = lines(0..20, |line| format!("   {} Text Line {line}", at * 100 + line));
            let id = at * 1_000;
            format!(
                "  {id} Group\n   {} Text New\n   {} Text {file}\n{more}\n   {} Button Delete",
                id + 1,
                id + 2,
                id + 3
            )
        });
        format!("1 Window Files\n 2 List Documents\n{rows}")
    };
    for now in [&["Budget", "Aims"][..], &["Budget"]] {
        assert_eq!(why(&far(&["Aims"]), 1_003, &far(now)), CHANGED, "{now:?}");
    }
    let anew = far(&["Aims"]).replace("3 Button", "4 Button");
    assert_eq!(why(&far(&["Aims"]), 1_003, &anew), Ok(1_004));
}

#[test]
fn nothing_but_itself_is_taken_for_one_of_several_that_nothing_tells_apart() {
    let twins = "
1 Window Files
 4 Text Recent
 2 Button Close
 3 Button Close
 5 Text Pinned";
    assert_eq!(why(twins, 3, twins), Ok(3), "the caller saw which one");
    let anew = twins.replace("2 Button", "22 Button").replace("3 Button", "23 Button");
    assert_eq!(why(twins, 3, &anew), Err(Stale::Alike));
    let one = anew.replace(" 22 Button Close\n", "");
    assert_eq!(why(twins, 3, &one), Err(Stale::Alike), "it may be the other one");
    let bare = "1 Window Files\n 2 Button Close\n 3 Button Close";
    assert_eq!(why(bare, 3, "1 Window Files\n 23 Button Close"), Err(Stale::Alike));
    // Nor does anything say which of them a new name beside it is of.
    assert_eq!(why(twins, 2, &twins.replace("4 Text Recent", "24 Text Recent")), CHANGED);
    // What moves above both of them could have told them apart.
    let jobs = "
1 Window Jobs
 2 Text 43% done
 3 Group
  4 Button Close
 5 Group
  6 Button Close";
    assert_eq!(why(jobs, 4, &jobs.replace("43%", "44%")), CHANGED);
    for (was, now, first, second) in
        [("Recent", "Older", CHANGED, CHANGED), ("Pinned", "Older", Ok(2), CHANGED)]
    {
        let other = twins.replace(was, now);
        assert_eq!(why(twins, 2, &other), first, "{was}");
        assert_eq!(why(twins, 3, &other), second, "{was}");
    }
    // Fields without a name are known by the text before them, and rows of buttons too.
    let form = "
1 Window Contact
 2 Text Phone
 3 Edit
 4 Text Mail
 5 Edit
 6 Button Next";
    assert_eq!(why(form, 5, &form.replace("Mail", "Password")), CHANGED);
    let tracks = "
1 Window Studio
 2 Text Drums
 3 Group
  4 Button Mute
  5 Button Solo
 6 Text Bass
 7 Group
  8 Button Mute
  9 Button Solo";
    assert_eq!(why(tracks, 8, &tracks.replace("Bass", "Voice")), CHANGED);
    assert_eq!(why(tracks, 9, &tracks.replace("8 Button Mute", "8 Button Unmute")), Ok(9));
    assert_eq!(why(tracks, 9, &tracks.replace("Drums", "Voice")), Ok(9));
}

#[test]
fn what_tells_a_row_from_the_others_never_changes() {
    let left = ["58", "48", "38", "28", "18"];
    let clock = ["0:11", "0:21", "0:31", "0:41", "0:51"];
    let jumps = ["0:41", "3:41", "6:41", "6:51", "7:01"];
    for (first, second, says, times) in [
        // It can stand after what the rows are called, after the button, or in one of them alone.
        ("3 Text Bill\n  4 Text {}\n  6 Button Open", "8 Text Bill\n  9 Text Paid", left, 4),
        ("3 Text Bill\n  6 Button Open\n  4 Text {}", "8 Text Bill", left, 4),
        // It is the first that differs, but no percentage where something else does.
        (
            "3 Text Bill\n  4 Text A\n  5 Text {} views\n  6 Button Open",
            "8 Text Bill\n  9 Text B\n  11 Text 3 views",
            left,
            1,
        ),
        (
            "3 Text Disk\n  4 Text {}%\n  5 Text C:\n  6 Button Open",
            "8 Text Disk\n  9 Text 9%\n  11 Text D:",
            left,
            0,
        ),
        ("3 Text Song A\n  6 Button Open\n  4 Text {} plays", "8 Text Song B", left, 1),
        // Where only a time tells them apart, it is that one.
        ("3 Text Free\n  4 Text {}:00\n  6 Button Open", "8 Text Free\n  9 Text 8:00", left, 4),
        ("3 Text Disk\n  4 Text {}%\n  6 Button Open", "8 Text Disk\n  9 Text 9%", left, 4),
        // What a row is called may go on as a clock does, and no more.
        ("3 Text {}%\n  6 Button Open", "8 Text C:", left, 4),
        ("3 Text {}\n  6 Button Open", "8 Text C:", clock, 1),
        ("3 Text {}\n  6 Button Open", "8 Text C:", jumps, 2),
    ] {
        let window =
            format!("1 Window Any\n 2 Group\n  {first}\n 7 Group\n  {second}\n  10 Button Open");
        assert_eq!(refusals(6, &says.map(|says| window.replace("{}", says))), times, "{window}");
    }
    // The one row of a list is called by its first text that says something.
    for first in ["Text", "Image Song"] {
        let window = format!(
            "1 Window Any\n 2 List\n  3 ListItem\n   4 {first}\n   5 Text Track {{}}\n   6 Button \
             Open"
        );
        assert_eq!(refusals(6, &left.map(|says| window.replace("{}", says))), 4, "{first}");
    }
    // The name of the first row has changed, and still tells it from the other one.
    let mixer = |name: &str, level: &str| {
        format!(
            "1 Window Studio\n 2 Group\n  3 Text Channel\n  4 Text {name}\n  5 Text {level} dB\n  \
             6 Button Mute\n 7 Group\n  8 Text Channel\n  9 Text Track 2\n  10 Text -9 dB\n  11 \
             Button Mute"
        )
    };
    let then = refused(&read(&mixer("Track 1", "-12")), 6, &mixer("Track 3", "-11"));
    assert_eq!(check(&then, 6, &mixer("Track 3", "-10")), Ok(6));
    assert!(check(&then, 6, &mixer("Track 4", "-11")).is_err());
    // It can be far from the button.
    let long = |names: &[&str]| {
        let row = |(id, name): (i32, &&str)| {
            let more = lines(10..40, |line| format!("  {id}{line} Text Line {line}"));
            format!(
                " {id}0 Group\n  {id}1 Text New\n  {id}2 Text {name}\n{more}\n  {id}3 Button Open"
            )
        };
        format!("1 Window Files\n{}", lines((1..).zip(names), row))
    };
    assert_eq!(why(&long(&["Aims", "Budget"]), 13, &long(&["Budget"])), CHANGED);
    assert_eq!(why(&long(&["Cleo", "Aims"]), 23, &long(&["Cleo", "Budget"])), CHANGED);
}
