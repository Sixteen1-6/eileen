//! Eileen's runtime around the core (BUILD.md sections 2.1, 2.2, 2.5, 2.12, 2.13, 2.16 and 6.4):
//! the driver loop that owns `Core`, the store, the bus, the memory sampler, the machine profile,
//! the loopback endpoint, path classification, the dispatcher pipe, the sidecar clients and the
//! flight recorder wiring. Built so far: [`driver`], [`bus`], [`console`], [`sampler`],
//! [`machine`], [`store`], [`sessions`], the hooks of [`loopback`], the [`door`] a worker's calls
//! pass, the server of [`dispatch`], the speech process and its pipe ([`speech`]), the slice's
//! resolver ([`bootstrap`]) and part of [`paths`].
//!
//! # Owns
//!
//! - The driver loop ([`driver`]: one task owns the core, inputs through a bounded channel,
//!   effects routed to components by family, the core's timers), the store, the bus with
//!   explicit `Lagged` ([`bus`]), the view `eileen run --console` prints from it ([`console`]),
//!   the sampler and the machine profile.
//! - The loopback endpoint and the hooks, the [`door`] at which a worker's call waits for the
//!   core's decision, `PathFact`, `GitFact` and `UrlFact` classification, the dispatcher, the tool
//!   `guard` that it answers itself, and the `session` and `dev` toolsets.
//! - The commands of section 3.5 it implements ([`cli`]) and the `fuzz_entry` functions for
//!   `incident_bundle`, `windows_path`, `worker_hook_payload`, `http_request` and `shell_facts`.
//!
//! # Does not own
//!
//! - Decisions (`eileen-core`), other crates' components, the composition root (`eileen-cli`),
//!   MCP itself (`eileen-mcp`) or child processes (`eileen-supervisor`).
//!
//! # Invariants
//!
//! - Every queue is bounded and every task starts through `eileen_rt` (`disallowed-methods`
//!   bans `unbounded_channel` and `tokio::spawn`); a full input queue answers `Backpressure`
//!   (`driver::tests::a_full_input_queue_answers_backpressure`).
//! - The core takes its first step as a run starts, once, with no input sent; what that step asks
//!   for is in the components' queues before any of them starts, so the audio component's queue
//!   starts with a resumed mute (`driver::tests::starting`).
//! - Each effect family has at most one component; a second claim, or a claim on `Timer`,
//!   refuses to start (`driver::tests::a_family_claimed_twice_refuses_to_start`).
//! - Inputs, a fired timer's included, reach the core in `seq` order with times that never run
//!   backwards, and a timer comes back at its `at` (WP2 acceptance 16,
//!   `driver::tests::inputs_take_seq_and_time_in_the_order_the_core_sees`).
//! - No input is stepped at a time past a pending timer's `at`: a timer due strictly earlier
//!   goes first, as in the simulator, even when tokio has not woken it yet
//!   (`driver::tests::timers::a_timer_due_before_an_input_is_stepped_first`).
//! - `Hud` snapshots reach their component at most 10 a second, the newest at each turn
//!   (`driver::tests::hud_snapshots_go_at_most_ten_a_second_ending_with_the_last`).
//! - A bus subscriber that never reads holds neither the core nor the others
//!   (`driver::tests::bus::a_subscriber_that_never_reads_never_holds_the_core`), and what it
//!   missed is counted by a `Lagged` notice (`bus::tests::every_event_is_delivered_or_counted`).
//! - No control character from an event's text reaches the console
//!   (`console::tests::text_from_outside_cannot_add_a_line_or_drive_the_terminal`), and words
//!   that did not name Eileen are counted there and never printed (`console::tests::screen`).
//! - On macOS a console run's `m` key is a mute press that names only the mute the console has
//!   printed for a second, so the core's compare and set alone unmutes
//!   (`driver::tests::real_core::console::a_console_key_unmutes_a_spoken_mute_and_a_stale_press_does_nothing`,
//!   `cli::run::view::keys::tests`); only one byte alone, from the run's own terminal in the
//!   foreground with stdout a terminal too, is a press, and the terminal gets its modes back
//!   however the run ends (`cli::run::view::tty::tests`).
//! - When a run ends, however it ends, every component's task has ended or been aborted
//!   (`driver::tests::stopping::a_core_panic_still_stops_every_component`).
//! - A session's tokens open only its own session, and nothing once it is closed
//!   (`sessions::tests`).
//! - The `PreToolUse` endpoint never answers `allow`; `allow` comes only from a held `approve`
//!   call after a `UserInput` approval (WP2 acceptance 3); no reply it can write says `allow`
//!   (`loopback::tests::the_guard_s_replies_are_the_recorded_shapes_and_never_allow`).
//! - A hook reaches the core only from inside its own session's job, with its own token, and
//!   never a brain's (`loopback::server::tests`).
//! - A worker's call that nobody decides in time is denied, and so is one that the [`door`] or the
//!   core has no room for (`loopback::server::tests`), or that waits when the door closes; a call
//!   that nobody waits for any more keeps no place (`door::tests`).
//! - A Codex's call runs only when the core lets it pass or a person says yes to the very input
//!   that was judged, and a call that a model makes of the hook's own tool is refused
//!   (`dispatch::server::tests::guard`).
//!   Each such call is on its session's record first, which names it once (`sessions::tests`).
//! - A shim is admitted only with its own session's token and role, as Eileen's own
//!   `eileen-shim`, from inside that session's job; the owner's only from outside every job
//!   (`dispatch::tests::every_role_is_admitted_only_from_its_own_place`,
//!   `dispatch::tests::a_token_opens_only_with_the_role_it_was_registered_with`).
//! - A tool its session is not served never reaches the core, a reply goes only to the connection
//!   and role it names, and no connection outlives its session (`dispatch::server::tests`).
//! - The audio side gets only connections of the speech process Eileen started last, and only the
//!   core starts or ends that process (`speech::tests`).
//! - No string of an `eileen.db` row holds a secret the redactor knows, and a purge reports done
//!   only once no copy of its rows is left in the file or its WAL (section 2.10 item 12):
//!   `store::db::tests::no_secret_reaches_any_row`,
//!   `store::db::tests::a_purge_removes_the_jobs_and_turns_rows_from_the_file_and_its_wal` and
//!   `store::tests::a_purge_a_reader_holds_back_is_reported_once_the_reader_lets_go`.
//! - Only a sampler or machine profile built `Real` (around the shell's `SystemMemory` or
//!   `MachineProbe`) writes under the machine root (sections 2.16 and 6.1; acceptances 12, 14):
//!   `sampler::tests::a_fake_source_reads_the_limit_and_writes_nothing` and
//!   `machine::tests::a_plan_is_written_whole_for_a_real_probe_only`.
//! - A doubtful path, spelling or scope entry never gets a lower class than an exact one, and a
//!   credential, browser-profile or data path keeps tier 3 (`paths::tests`); a run-wide list
//!   holds only full paths, so no variable can make every path `Unknown` (`paths::wide::tests`).
//! - What a shell line's paths and git commands lead to is looked up without a shell and without
//!   git, and a doubt is never settled: a path that has two readings is `Unknown`
//!   (`paths::shell::tests`), and a repository that git might not use has no fact
//!   (`paths::repository::tests`). No fact that a posted hook brings along reaches the core
//!   (`loopback::server::tests::lines`).
//! - Every command here but `run`, `incident show` and `doctor machine` says it is not built
//!   yet (`eileen-cli`'s `every_command_of_section_3_5_says_not_built_yet`), and so does every
//!   flag of `run` whose part is not built (`cli::run::tests`).
//!
//! # Boundaries
//!
//! - Called by `eileen-cli`.
//! - May depend on `eileen-core`, `eileen-record`, `eileen-replay`, `eileen-config`,
//!   `eileen-mcp`, `eileen-supervisor`, `eileen-buildguard` (`samples` and `clock::RealClock`),
//!   `eileen-platform`, `eileen-rt`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`.
//! - Must not depend on a component's crate (`eileen-harness`, `eileen-audio`, `eileen-learn`
//!   and the like, which `eileen-cli` wires) or on rmcp except through `eileen-mcp`, nor know
//!   vendor CLI flags (section 3.1); nor on vendored C outside `eileen-runtime::store`
//!   (check 24), or on a `-win` or `-linux` crate (check 15).
//! - Wire types: the loopback endpoint's JSON and the store's rows, built from contract types.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-runtime`.
//! - Layers: unit and table tests (the driver and the bus on paused tokio time, path classes,
//!   the HTTP parser), an insta snapshot of the console's lines, shuttle tests of the bus and the supervisor glue, the redaction canary, the
//!   end-to-end smoke with stubs, and `it::fuzz_corpus`, which replays the seeds of all five
//!   targets.
//! - A bug here starts as an event out of order, a lagging subscriber that lost events silently,
//!   or a path in the wrong class.
//!
//! # Traps
//!
//! - The store's SQLite runs on the blocking pool, never on a runtime worker
//!   (`eileen-runtime::store` is the only module here that may use vendored C).
//! - A component sends an input's `seq` and times as zero (a non-zero `seq` fails a soft
//!   assertion): the queue's receiving end in the driver stamps them as it hands the input to the
//!   core, and stamps a fired timer the same way, never through its own queue.
//! - The first input of every run is the driver's own `Timer(TimerId(0))`, `seq` 1: a test that
//!   counts steps or reads a recording sees it before anything a component sends. `TimerId(0)`
//!   stands for the run's start until an amendment names it, so a reader of a recording must not
//!   take that first timer for one the core set.
//! - A full component queue holds the driver, and the core with it, until there is room: no
//!   input is stepped and no timer fires meanwhile, the core's own deadlines included, though
//!   shutdown and any component's end still end the run. So a component keeps taking effects
//!   while it waits on anything else.
//! - The console's mute key sets the terminal's modes (no echo, no line editing) for the run. A run
//!   killed by SIGKILL or SIGQUIT leaves them so; `stty sane` mends the terminal. The key numbers
//!   its presses as the shell does, and a Mac shell, once WP13 wires one, must share or replace it.
//! - `RunError::Component` keeps the component's words as `Personal`, out of its message, since
//!   they can quote a path: log `message.get()` only under `pii.message`.
//!
//! # Logs and tracing
//!
//! - Span `core.step` (DEBUG, one per input: `seq`, `input`, `effects`); events `turn.answered` (one
//!   per spoken turn answered aloud: how long it took to start), `effect.unserved` (once per family
//!   per run) and `component.ended` (its error in `pii.message`); components warn once per kind of
//!   failure. The bus and the console log nothing; the lag probe is W2 work.
//!
//! # Do not change without a decision record
//!
//! - The loopback endpoint's routes and token rules, and the dispatcher's caller verification.

#![forbid(unsafe_code)]

/// The trait of every component the runtime starts (section 3.3.15), named here so the
/// composition root reaches it through the crate that runs the components.
pub use eileen_contracts::ports::Component;

pub mod bootstrap;
pub mod bus;
pub mod cli;
pub mod console;
pub mod dispatch;
pub mod door;
pub mod driver;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod loopback;
pub mod machine;
pub mod paths;
pub mod pipes;
pub mod sampler;
pub mod sessions;
pub mod speech;
pub mod store;
mod trouble;
