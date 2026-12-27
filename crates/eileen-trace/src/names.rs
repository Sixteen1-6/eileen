//! Every span and event name Eileen emits, with its allowed parents and its fields.
//!
//! Names are constants so grepping one finds every place that emits it, and low in
//! cardinality: IDs, tool names and paths go in fields, never in a name (observability report
//! section 2.4). [`ALL`] is the span-parent table [`crate::schema::check`] enforces; adding a
//! span means adding its constant and its row, and moving one under another parent without
//! updating the row fails the check.
//!
//! A field named `traceparent` on a span records a parent in another process (a W3C
//! `traceparent` from an MCP request's `_meta` or a speech frame).

/// Whether a name is a span or an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A span: it has a duration and children.
    Span,
    /// An event: a point in time inside a span, or at the root.
    Event,
}

/// Where a span may sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Parent {
    /// No parent: a trace of its own.
    Root,
    /// This span, in the same process.
    Span(&'static str),
    /// This span, in another process of the same trace (through `traceparent`).
    Remote(&'static str),
    /// Anywhere (watchdog spans land under whatever was blocked).
    Any,
}

/// One row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameDef {
    /// The name.
    pub name: &'static str,
    /// Span or event.
    pub kind: Kind,
    /// The process that emits it.
    pub process: &'static str,
    /// Where it may sit.
    pub parents: &'static [Parent],
    /// A child that may outlive its parent (a job outlives the turn that started it).
    pub may_outlive_parent: bool,
    /// Its fields (`pii.` fields carry user content).
    pub fields: &'static [&'static str],
}

/// The name of the field that carries a remote parent's W3C `traceparent`.
pub const REMOTE_PARENT_FIELD: &str = "traceparent";

macro_rules! names {
    ($( $(#[$doc:meta])* $konst:ident = $name:literal, $kind:ident, $process:literal,
        parents: [$($parent:expr),* $(,)?], outlives: $outlives:literal, fields: [$($field:literal),* $(,)?]; )*) => {
        $( $(#[$doc])* pub const $konst: &str = $name; )*

        /// The whole table, in declaration order.
        pub const ALL: &[NameDef] = &[
            $( NameDef {
                name: $name,
                kind: Kind::$kind,
                process: $process,
                parents: &[$($parent),*],
                may_outlive_parent: $outlives,
                fields: &[$($field),*],
            }, )*
        ];
    };
}

use Parent::{Any, Remote, Root, Span};

names! {
    /// A user turn, the root of its trace.
    TURN = "turn", Span, "core", parents: [Root], outlives: false, fields: ["turn_id", "source", "outcome"];
    /// A stretch of speech the voice activity detector found, under the core's turn.
    SPEECH_SEGMENT = "speech.segment", Span, "speech", parents: [Remote(TURN)], outlives: false,
        fields: ["turn_id", "seg", "start_ms", "dur_ms", "vad_max"];
    /// End-of-turn detection.
    TURN_DETECT = "turn.detect", Span, "speech", parents: [Remote(TURN)], outlives: false,
        fields: ["silence_ms", "smart_turn_p", "decision"];
    /// Streaming recognition of a segment.
    STT_STREAM = "stt.stream", Span, "speech", parents: [Span(SPEECH_SEGMENT)], outlives: false,
        fields: ["model", "first_partial_ms", "final_ms", "pii.transcript"];
    /// Whether the turn was addressed to Eileen.
    ADDRESSEE = "addressee", Span, "core", parents: [Span(TURN)], outlives: false, fields: ["decision", "reason"];
    /// The route a turn takes.
    ROUTER_DECIDE = "router.decide", Span, "core", parents: [Span(TURN)], outlives: false,
        fields: ["route", "depth", "skill", "reason"];
    /// One brain turn.
    BRAIN_TURN = "brain.turn", Span, "core", parents: [Span(TURN)], outlives: false,
        fields: ["claude.session_id", "ttft_ms", "input_tokens", "output_tokens", "cache_read"];
    /// A deterministic fast-path command.
    FASTPATH_RUN = "fastpath.run", Span, "core", parents: [Span(TURN)], outlives: false, fields: ["command"];
    /// A job, which may outlive the turn that started it.
    JOB = "job", Span, "core", parents: [Span(TURN), Root], outlives: true, fields: ["job_id", "kind", "route", "origin_turn"];
    /// A pooled worker session starting, before any job exists.
    POOL_START = "pool.start", Span, "core", parents: [Root], outlives: false, fields: ["pool", "ws_id"];
    /// Binding a pooled session to a job (span links to the pool start and the job).
    POOL_BIND = "pool.bind", Span, "core", parents: [Span(JOB)], outlives: false, fields: ["ws_id", "job_id"];
    /// A model-free replay of a skill.
    REPLAY_RUN = "replay.run", Span, "core", parents: [Span(JOB)], outlives: false, fields: ["skill", "version"];
    /// One step of a replay.
    REPLAY_STEP = "replay.step", Span, "core", parents: [Span(REPLAY_RUN)], outlives: false, fields: ["step", "rung"];
    /// A worker session bound to a job.
    WORKER_SESSION = "worker.session", Span, "core", parents: [Span(JOB)], outlives: false,
        fields: ["route", "claude.session_id", "pid"];
    /// One tool use a worker reported.
    WORKER_TOOL_USE = "worker.tool_use", Span, "core", parents: [Span(WORKER_SESSION)], outlives: false,
        fields: ["tool_use_id", "tool"];
    /// One tool call through the dispatcher.
    DISPATCH_CALL = "dispatch.call", Span, "core",
        parents: [Span(WORKER_TOOL_USE), Span(BRAIN_TURN), Span(FASTPATH_RUN), Span(REPLAY_STEP)], outlives: false,
        fields: ["call_id", "tool", "origin", "tier", "decision"];
    /// Waiting for the user's approval.
    APPROVAL_WAIT = "approval.wait", Span, "core", parents: [Span(DISPATCH_CALL)], outlives: false,
        fields: ["tier", "answer", "wait_ms"];
    /// An MCP request to a sidecar.
    MCP_CALL = "mcp.call", Span, "core", parents: [Span(DISPATCH_CALL)], outlives: false,
        fields: ["otel.name", "mcp.method.name"];
    /// A capture in the desktop sidecar.
    DESKTOP_CAPTURE = "desktop.capture", Span, "desktop", parents: [Remote(MCP_CALL)], outlives: false,
        fields: ["target", "blob"];
    /// An action in the desktop sidecar.
    DESKTOP_ACTION = "desktop.action", Span, "desktop", parents: [Remote(MCP_CALL)], outlives: false,
        fields: ["action", "rung", "result"];
    /// A call in the apps sidecar.
    APPS_CALL = "apps.call", Span, "apps", parents: [Remote(MCP_CALL)], outlives: false,
        fields: ["target", "rung", "result"];
    /// Eileen speaking: a reply under its turn, narration under its job, or an announcement
    /// with neither (a reminder), which starts a trace of its own. The observability report's
    /// table lists only the first two; `docs/wp/WP0-foundation.md` records why the root stays.
    SPEAK = "speak", Span, "core", parents: [Span(TURN), Span(JOB), Root], outlives: false,
        fields: ["speak_id", "cause", "chars"];
    /// Synthesis in the speech process.
    TTS_SYNTH = "tts.synth", Span, "speech", parents: [Remote(SPEAK)], outlives: false,
        fields: ["voice", "first_audio_ms"];
    /// Playback of an utterance.
    AUDIO_PLAY = "audio.play", Span, "core", parents: [Span(SPEAK)], outlives: false,
        fields: ["played_samples", "heard_chars", "interrupted"];
    /// A barge-in.
    BARGEIN = "bargein", Span, "core", parents: [Span(SPEAK)], outlives: false, fields: ["detect_ms"];
    /// Recording a learning step.
    LEARN_RECORD = "learn.record", Span, "core", parents: [Span(JOB)], outlives: false, fields: ["job_id", "step"];
    /// A librarian run.
    LIBRARIAN_RUN = "librarian.run", Span, "core", parents: [Root, Any], outlives: false, fields: ["skills"];
    /// The supervisor restarting a child.
    SUPERVISOR_RESTART = "supervisor.restart", Span, "core", parents: [Root, Any], outlives: false,
        fields: ["child", "attempt", "delay_ms"];
    /// Writing an incident bundle.
    INCIDENT_CAPTURE = "incident.capture", Span, "core", parents: [Root, Any], outlives: false,
        fields: ["incident_id", "trigger"];
    /// The async runtime woke late; lands under whatever was blocked.
    RUNTIME_STALLED = "runtime.stalled", Span, "core", parents: [Root, Any], outlives: false, fields: ["late_ms"];
    /// One `Core::step`, which the runtime's driver opens at DEBUG around each input: the input's
    /// place in the replay order, its kind and how many effects it caused. The core's own spans
    /// name their parents, so none of them sits under it.
    CORE_STEP = "core.step", Span, "core", parents: [Root], outlives: false, fields: ["seq", "input", "effects"];

    /// A span took longer than its threshold (the slow-span layer).
    SPAN_SLOW = "span.slow", Event, "all", parents: [Any], outlives: false,
        fields: ["span", "dur_ms", "threshold_ms", "children", "slowest_child", "slowest_child_ms"];
    /// A soft assertion failed (`always!` or `never!`).
    SOFT_ASSERT_FAILED = "soft_assert.failed", Event, "all", parents: [Any], outlives: false,
        fields: ["file", "line", "message"];
    /// Tracing started without the `log` bridge: a `log` logger was set first (an
    /// `env_logger::init()`, say), and records logged through `log` go to it.
    LOG_BRIDGE_FAILED = "log_bridge.failed", Event, "all", parents: [Any], outlives: false, fields: ["error"];
    /// A task started through `eileen_rt::task` panicked; the message can quote anything.
    TASK_PANICKED = "task.panicked", Event, "all", parents: [Any], outlives: false, fields: ["task", "pii.message"];
    /// A bounded channel was full and a send was refused or had to wait.
    CHANNEL_FULL = "channel.full", Event, "all", parents: [Any], outlives: false,
        fields: ["channel", "capacity", "times"];
    /// The supervisor started a child.
    CHILD_SPAWNED = "child.spawned", Event, "all", parents: [Any], outlives: false, fields: ["child", "pid", "class"];
    /// A line a child wrote to stderr, which can quote paths and prompt text.
    CHILD_STDERR = "child.stderr", Event, "all", parents: [Any], outlives: false, fields: ["child", "pii.line"];
    /// A child exited.
    CHILD_EXITED = "child.exited", Event, "all", parents: [Any], outlives: false, fields: ["child", "code"];
    /// Windows would not opt a process out of being slowed down as one in the background: `child`,
    /// or without one the process that says so.
    QOS_REFUSED = "qos.refused", Event, "all", parents: [Any], outlives: false, fields: ["child", "error"];
    /// A child missed its heartbeat.
    HEARTBEAT_MISSED = "heartbeat.missed", Event, "all", parents: [Any], outlives: false, fields: ["child", "silent_ms"];
    /// The harness killed a worker or brain session for what its CLI reported: `eileen` not
    /// connected, an auto-memory folder, a version too old, no sign-in, or an account that the
    /// vendor does not serve, say (sections 2.5 and 3.3.8, D77). The reason is the driver's own
    /// text.
    WORKER_REFUSED = "worker.refused", Event, "core", parents: [Any], outlives: false, fields: ["ws_id", "reason"];
    /// A fault in a worker or brain session: a start that failed other than by refusal, before
    /// its process existed too, a write that failed, a turn gone silent, a call to the model that
    /// the CLI gave up on, with its cause, a control reply that matched nothing or carried an error,
    /// requests left unanswered, a kill whose exit was not seen. The fault is the driver's own text,
    /// never the CLI's.
    WORKER_FAULT = "worker.fault", Event, "core", parents: [Any], outlives: false, fields: ["ws_id", "fault"];
    /// The CLI started a session without one of its plugins or MCP servers. The name and the
    /// type are the CLI's, kept only when each is a plain identifier; its message is not logged.
    WORKER_LOAD_FAILED = "worker.load_failed", Event, "core", parents: [Any], outlives: false, fields: ["ws_id", "part", "part_name", "error_type"];
    /// The CLI replaced a session's conversation so far with a summary.
    WORKER_COMPACTED = "worker.compacted", Event, "core", parents: [Any], outlives: false, fields: ["ws_id", "trigger", "pre_tokens", "post_tokens"];
    /// A call to another process passed its deadline.
    DEADLINE_PASSED = "deadline.passed", Event, "all", parents: [Any], outlives: false, fields: ["call", "deadline_ms"];
    /// The driver dropped an effect no running component serves, logged once per family per
    /// run; `component` names the one that served it before it ended, or is `none`.
    EFFECT_UNSERVED = "effect.unserved", Event, "core", parents: [Any], outlives: false, fields: ["family", "component"];
    /// A turn the person spoke was answered aloud, once, at the answer's first sound: how long that
    /// took from the end of their speech, and its parts, which `eileen-runtime`'s
    /// `driver/answer.rs` defines. The two that need the time of the speech are left out when it is
    /// not known.
    TURN_ANSWERED = "turn.answered", Event, "core", parents: [Any], outlives: false,
        fields: ["turn_id", "route", "first_sound_ms", "silence_ms", "settle_ms", "words_ms", "voice_ms"];
    /// A component's task ended other than by stopping when asked: with an error, a panic, by
    /// returning early, or aborted when it did not stop in time. A component's error text can
    /// quote a path, so it goes in `pii.message`.
    COMPONENT_ENDED = "component.ended", Event, "core", parents: [Any], outlives: false,
        fields: ["component", "outcome", "pii.message"];
    /// The time zone's rules could not be read at start, so "what time is it" speaks UTC until
    /// the next start.
    LOCAL_TIME_UNREAD = "local_time.unread", Event, "core", parents: [Any], outlives: false, fields: ["error"];
    /// The OS would not let the process have more files open, so a connection or a child that
    /// needs one past what it may have fails.
    FILES_FEW = "files.few", Event, "core", parents: [Any], outlives: false, fields: ["error"];
    /// The OS would not deliver the stop signal `signal` names, so the run does not stop at it:
    /// another stop signal, a component's failure or a kill from outside still ends it.
    SIGNAL_UNHEARD = "signal.unheard", Event, "core", parents: [Any], outlives: false, fields: ["signal", "error"];
    /// The run heard a stop signal: `sigint`, `sigterm` or `sighup` on Unix, `ctrl_c` elsewhere.
    /// The first asks the components to stop; then a second Ctrl+C drops the run at once.
    SIGNAL_RECEIVED = "signal.received", Event, "core", parents: [Any], outlives: false, fields: ["signal"];
    /// The run serves no dispatcher, so no session's shim can connect: the OS has no pipes for
    /// Eileen, or the owner's pipe is taken, by another Eileen or by something else at its name.
    DISPATCHER_UNSERVED = "dispatcher.unserved", Event, "core", parents: [Any], outlives: false, fields: ["reason"];
    /// The OS has no pipes for Eileen, so the run starts no speech process, hears nothing and
    /// speaks nothing.
    SPEECH_UNSERVED = "speech.unserved", Event, "core", parents: [Any], outlives: false, fields: ["reason"];
    /// A part of the shell the run goes on without, and why: the `shell` itself, which did not
    /// start, so there is no tray and no hotkey, logged again only for another reason while it is
    /// tried again; or `toasts`, logged once until one is shown.
    SHELL_UNSERVED = "shell.unserved", Event, "core", parents: [Any], outlives: false, fields: ["part", "reason"];
    /// The ways the user has to mute and unmute besides speech, at start and after each change:
    /// `ready`, or why not.
    SHELL_MUTES = "shell.mutes", Event, "core", parents: [Any], outlives: false, fields: ["hotkey", "tray"];
    /// A flag of `eileen run` put a test's part in place of a real one: a recording for the
    /// microphone, a file for the speakers, or a stub for the speech models or the claude CLI.
    /// One line per flag at start, one with `silent` (`microphone`) when a test has no recording,
    /// and one with `error` when a stub's script could not be placed.
    TEST_ROUTE = "test.route", Event, "core", parents: [Any], outlives: false, fields: ["flag", "silent", "error"];
    /// The run lacks a real device it would use: Eileen has none on this OS yet (`no_devices`),
    /// or no microphone (`no_microphone`) or no speakers (`no_speakers`) here, or the run has no
    /// speech process, so it opens neither (`no_speech`). Once at start.
    SOUND_UNSERVED = "sound.unserved", Event, "core", parents: [Any], outlives: false, fields: ["reason"];
    /// A run's real microphone and speakers, in words for the person at it: one line at start
    /// without fields, then one each time the `device` stops working or works again, or another
    /// program takes the microphone or lets go of it.
    SOUND_DEVICE = "sound.device", Event, "core", parents: [Any], outlives: false, fields: ["device", "state"];
    /// A part of the harness's configuration could not be found at start: the shim or the
    /// `claude` executable, without which a session's start refuses, or the jobs folder, without
    /// which general jobs work in Eileen's data folder.
    HARNESS_UNSET = "harness.unset", Event, "core", parents: [Any], outlives: false, fields: ["part", "error"];
    /// The run-wide folders were read in part: variables that could not be used, and folders
    /// whose final path could not be read.
    PATHS_PARTIAL = "paths.partial", Event, "core", parents: [Any], outlives: false, fields: ["unread", "unresolved"];
    /// The HUD could not read a state of the core's, so it says that what it shows may be old.
    HUD_STATE_REFUSED = "hud.state_refused", Event, "hud", parents: [Any], outlives: false, fields: ["error"];
    /// The HUD's windows could not be drawn and are hidden: once, until they are drawn again or
    /// the reason is another.
    HUD_UNDRAWN = "hud.undrawn", Event, "hud", parents: [Any], outlives: false, fields: ["error"];
    /// A click that counted did not get to the core.
    HUD_CLICK_LOST = "hud.click_lost", Event, "hud", parents: [Any], outlives: false, fields: ["error"];
    /// What macOS says of where a press on the HUD's demo came from: the `pid` of the process that
    /// made it, 0 for none, and whether the `device` whose event it carries is `attached`, `virtual`
    /// (made up by a program) or `gone`. It is `absent` without such an event, and `unknown` where
    /// this macOS does not say. The `sender` is the number that the press has for the device, and the
    /// `chain` the classes that this and all that it is attached to go by. At debug level.
    HUD_CLICK_SOURCE = "hud.click_source", Event, "hud", parents: [Any], outlives: false, fields: ["pid", "device", "sender", "chain"];
    /// The core's states can no longer be read, so the HUD's process ends.
    HUD_PIPE_BROKEN = "hud.pipe_broken", Event, "hud", parents: [Any], outlives: false, fields: ["error"];
}

/// The row for `name`, if it is declared.
#[must_use]
pub fn lookup(name: &str) -> Option<&'static NameDef> {
    ALL.iter().find(|def| def.name == name)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{ALL, Kind, Parent, lookup};

    #[test]
    fn names_are_unique_lower_case_and_dotted() {
        let mut seen = BTreeSet::new();
        for def in ALL {
            assert!(seen.insert(def.name), "{} declared twice", def.name);
            assert!(
                def.name.bytes().all(|b| b.is_ascii_lowercase() || b == b'.' || b == b'_'),
                "{} is low cardinality and lower case",
                def.name
            );
            assert!(!def.parents.is_empty(), "{} has a parent rule", def.name);
        }
    }

    #[test]
    fn every_named_parent_is_a_declared_span() {
        for def in ALL {
            for parent in def.parents {
                if let Parent::Span(name) | Parent::Remote(name) = parent {
                    let parent_def =
                        lookup(name).unwrap_or_else(|| panic!("{name} is not declared"));
                    assert_eq!(parent_def.kind, Kind::Span, "{} is a span", parent_def.name);
                }
            }
        }
    }
}
