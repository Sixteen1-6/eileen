//! What can happen next, and how often each of it is drawn.

use eileen_mesh::serve::Shows;
use eileen_platform::CheckAnswer;
use proptest::prelude::*;

use super::super::super::words::LEAST_COLUMNS;

#[derive(Debug, Clone, Copy)]
pub(super) enum Step {
    /// An agent wants something, and waits so many seconds for it.
    Wants(u8, Kind, u32),
    /// Its computer closes one of its requests.
    Closes(usize),
    /// This computer looks at what is open.
    Look,
    /// The system says whether it can ask the person, if it was asked.
    Says(Says),
    /// The person typed this line, so many milliseconds before it is read.
    Types(&'static str, u64),
    /// The system's check ends, and its window has gone.
    Ends(CheckAnswer),
    /// One of the answers that are on their way comes to its end.
    Arrives(usize, Way),
    /// Milliseconds pass.
    Wait(u64),
    /// This computer sleeps for so many, and no timer rings.
    Sleeps(u64),
    /// The terminal stands still for so many milliseconds when something is written next.
    StandsStill(u64),
    /// The window has so many columns now.
    Resizes(usize),
    /// Nobody can type any more, or nothing can be written.
    Leaves,
    Tears,
    /// One of the computers says this of one time that everything is allowed there, and shows the
    /// next ones at once only if it is a yes. Whether this computer looks at that now.
    Shows(usize, Shows, bool),
    /// The disk takes no row from now on, or takes them again.
    Fills(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Plain,
    /// The same call again can be allowed with it.
    Same,
    Finger,
    Unknown,
    Blocked,
    BlockedWipe,
}

/// Whether the system can ask the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Says {
    Yes,
    No,
    /// It did not say so in time.
    Nothing,
}

/// What a person types to allow everything.
pub(super) const WISHES: [&str; 5] = [
    "allow everything",
    "allow everything on studio for 1 minute",
    "allow everything for agent-1 for 5 minutes",
    "allow everything for agent-2 until I turn it off",
    "allow everything until I turn it off",
];

/// How an answer went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    GetsThere,
    Fails,
    /// Nobody hears whether it got there, which it did if so.
    IsLost(bool),
    IsLate,
    /// A yes to something that could not be shown here.
    NotShown,
    /// A yes by the bypass mode where that computer does not show it.
    NoMode,
}

/// Any step. Of about a hundred, so many are lines that the person `types`.
pub(super) fn step(types: u32) -> impl Strategy<Value = Step> {
    let kind = prop_oneof![
        5 => Just(Kind::Plain),
        3 => Just(Kind::Same),
        2 => Just(Kind::Finger),
        1 => Just(Kind::Unknown),
        2 => Just(Kind::Blocked),
        1 => Just(Kind::BlockedWipe),
    ];
    let line = prop_oneof![
        6 => Just("yes"),
        2 => Just("always"),
        1 => Just("yes, but only the tests"),
        5 => Just("no"),
        1 => Just("no, use the tests"),
        1 => Just("hm"),
        2 => Just("ask again"),
        1 => Just("ask again agent-1"),
        5 => prop::sample::select(&WISHES[..]),
        1 => Just("off"),
    ];
    let end = prop_oneof![
        6 => Just(CheckAnswer::Allowed),
        2 => Just(CheckAnswer::Denied),
        1 => Just(CheckAnswer::NotRecognized),
        1 => Just(CheckAnswer::Closed),
        1 => Just(CheckAnswer::Busy),
    ];
    let way = prop_oneof![
        6 => Just(Way::GetsThere),
        3 => Just(Way::Fails),
        2 => any::<bool>().prop_map(Way::IsLost),
        1 => Just(Way::IsLate),
        1 => Just(Way::NotShown),
        1 => Just(Way::NoMode),
    ];
    let shows = prop_oneof![
        6 => Just(Shows::Yes),
        3 => Just(Shows::NotYet),
        1 => Just(Shows::No),
        1 => Just(Shows::TooOld),
    ];
    let says = prop_oneof![6 => Just(Says::Yes), 1 => Just(Says::No), 1 => Just(Says::Nothing)];
    let time = prop_oneof![4 => 0_u64..1_500, 2 => 1_500_u64..40_000, 1 => 40_000_u64..900_000];
    prop_oneof![
        12 => (1_u8..4, kind, 1_u32..600).prop_map(|(agent, kind, waits_s)| {
            Step::Wants(agent, kind, waits_s)
        }),
        2 => (0_usize..8).prop_map(Step::Closes),
        12 => Just(Step::Look),
        12 => says.prop_map(Step::Says),
        types => (line, prop_oneof![6 => Just(0_u64), 1 => 1_u64..3_000])
            .prop_map(|(line, ago)| Step::Types(line, ago)),
        10 => end.prop_map(Step::Ends),
        12 => (0_usize..4, way).prop_map(|(which, way)| Step::Arrives(which, way)),
        16 => time.clone().prop_map(Step::Wait),
        1 => time.prop_map(Step::Sleeps),
        1 => prop_oneof![3 => 1_u64..5_000, 1 => 5_000_u64..200_000].prop_map(Step::StandsStill),
        2 => prop_oneof![1 => 20_usize..LEAST_COLUMNS, 4 => LEAST_COLUMNS..100]
            .prop_map(Step::Resizes),
        1 => prop_oneof![1 => Just(Step::Leaves), 1 => Just(Step::Tears), 8 => Just(Step::Look)],
        6 => (0_usize..4, shows, prop_oneof![4 => Just(true), 1 => Just(false)])
            .prop_map(|(which, shows, looks)| Step::Shows(which, shows, looks)),
        1 => prop_oneof![1 => Just(true), 3 => Just(false)].prop_map(Step::Fills),
    ]
}
