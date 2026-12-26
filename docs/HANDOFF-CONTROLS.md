# What Eileen still controls after a handoff

Eileen does a task through Claude jobs that it starts and checks, or hands it to another AI that
works on its own. This page says which of Eileen's controls still hold after such a handoff and
which do not, and keeps what is built apart from what is only planned. It covers the tasks Eileen
gives away (decisions
[D97](DECISIONS.md#d97-eileen-hands-tasks-to-any-model-that-can-drive-the-screen-keeps-working-beside-it-and-can-always-stop-it)
and [D104](DECISIONS.md#d104-an-ai-that-eileen-cannot-stop-before-each-action-works-on-a-copy)), and
further down the agents you connect to Eileen's tools yourself (D105).
The planned `/eileen:handoff`, which will give Eileen a Claude session to continue, is something
else.

## In short

- **Eileen cannot hand a task to another AI yet.** Every control on a handoff below is a plan.
- **"Built" means code on `main` that a named test holds.** Nobody can use it yet: a normal run
  now hears speech, on a Mac too (started in a terminal, it asks macOS for the microphone
  once), but nothing takes typed requests yet, so only tests start or cancel a job.
- **In Eileen's own Claude jobs, every action is checked before it happens.** Today a job reads and
  changes files in a new folder of its own, and every other action is refused. The check works
  because the claude CLI asks each time and takes no answer as a no. Nothing in the operating
  system fences a job in yet; a real sandbox is planned for v0.2.
- **In an AI that drives the screen, such as OpenAI's Skydive, no action is checked by Eileen.**
  What it clicks, types, sends, buys or deletes never waits for an okay in Eileen. Its maker's own
  safeguards are the only check. The owner accepted this for runs while you are away (D97): no pauses
  and no time limit of Eileen's, and a receipt of every run. The plan sets no other limit at the desk
  (BUILD.md section 2.18).
- **What Eileen is to do in that case**: stop the other AI when you say "stop", the way you would do
  it yourself, end its program if that fails and tell you if even that fails; keep its own hands off
  the mouse meanwhile; put nothing private in the request beyond what you said; and never approve or
  sign in to anything for it.

## Control by control

A task can be held by one of three:

- **Eileen's own job**: the claude CLI, started and checked by Eileen.
- **Another coding AI**: Codex, for example, through its own command line. Rows 3, 10 and 12 describe
  one that works on a copy of your files; one that passes Eileen's test runs as Eileen's own job does.
- **A screen driver**: Skydive, for example. It takes a task in words and uses the mouse and
  keyboard itself.

| | Control | Eileen's own job | Another coding AI | A screen driver |
|---|---|---|---|---|
| 1 | Each action is checked before it happens | **Built** | Planned, for an AI that passes Eileen's own test of it. Any other works on a copy of your files | **No** |
| 2 | Sending, deleting, pushing and spending wait for your okay | **Built** for going on once Claude bills usage credits. The rest is planned, and refused until then, which is **built** too | Planned. An AI that could do them unchecked is not started | **No** |
| 3 | Only the job's own files are in reach | **Built** | Planned: your files change only when you accept the result. What keeps it from writing elsewhere is still to be designed | **No.** It reaches whatever you can reach |
| 4 | Credentials, payments and security settings are off limits | **Built**: credential files are refused, and no tool can sign in, pay or change a setting | Planned | **No.** Planned: Eileen never types a password or a key for it |
| 5 | Text on a page or screen cannot start or approve anything | **Built** for starting, changing and cancelling a job, and for your yes to usage credits. Approving what a job does is not built | Planned | Planned in Eileen. In the driver, **no**: a page can mislead it |
| 6 | Your word ends it | **Built**, with the gaps under Proof: "cancel" ends the job and what runs under it. "Stop" only silences Eileen | Planned | Planned: "stop", spoken or from your phone, asks it to stop as you would, for Skydive with its own Stop button. If Eileen has not seen it stop 2 s later, its program is ended, and if Eileen has not seen that go 3 s after, you are told. A driver still without the task never gets it |
| 7 | Moving your mouse stops it | Planned: its work on the screen stops until you say "continue" | It uses no mouse | **Not for sure.** Skydive can pause, and may go on when you let go |
| 8 | Only one of them uses the mouse and keyboard at a time | Planned | It uses neither | Planned: Eileen's own jobs keep off both while it works, and two drivers never share a desktop |
| 9 | It ends when Eileen ends | **Built** on Windows and Linux, with the gaps under Proof. Planned on a Mac, where it can outlive a crash of Eileen | Planned | **No.** It is your own app and carries on |
| 10 | "Undo that" takes it back | Planned | Planned: your files stay as they were until you accept | **No** |
| 11 | A record says what was done | Planned | Planned | Planned: a receipt of what Eileen saw change, with a list of what it could not see |
| 12 | "Done" is checked, not only claimed | **No.** A job is done when Claude says so. Eileen repeats Claude's words and says whose they are | You see the result before you accept it (planned) | **No.** Planned: "stopped" is said only after a check |
| 13 | What leaves your computer | The task and the files the job reads, to Claude. Planned: your notes that bear on it | The task and what it reads, to its maker. Planned: your notes only after one yes at the start, which covers every AI and which you can turn off for each | **Your whole screen**, to its maker, while it works |

A Claude job on another of your computers through Mesh is planned (D96) with the same check, and
your okay is asked for here. Starting one is to ask nobody: pairing the two computers was your yes
(BUILD.md section 6.13). On a computer you switch to OpenHarness, somebody else's program runs the
agents, so do not count on the first column there.

**When you allow everything for a while.** This is planned (decision
[D109](DECISIONS.md#d109-for-a-while-the-user-can-allow-everything), BUILD.md section 2.20): a mode that
only your finger or your computer's password turns on, that you always see, and that ends after an hour
unless you say otherwise.
While it is on, rows 1 to 4 hold back nothing in Eileen's own jobs: they may send, pay, delete and type
a password unasked. Two things stay. No agent reaches the mode's own switch or its log, and wiping your
home folder or a whole disk asks for your finger again. Both are rules, not walls: a program that an
agent writes and runs has your rights. The mode changes nothing for a screen driver, which follows its
maker's safeguards either way.

## What to know about Skydive

What it sees, its safeguards and its own stop are from OpenAI's pages, read on 2026-12-24:
[the feature](https://learn.chatgpt.com/docs/features/skydive),
[the announcement](https://openai.com/index/meet-skydive/) and
[the help page](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows).

- **What it sees.** Skydive sends live video of the whole desktop to OpenAI's model. OpenAI says it
  keeps no picture, video or sound, but may keep a transcript and a written summary of the screen
  when a safety check flags something.
- **Its own safeguards.** OpenAI says that it checks what Skydive is about to do and can block it,
  and that Skydive asks for your review and pauses a few seconds before certain actions, such as
  sending a message or deleting a file for good. The pages do not say what happens when nobody
  answers, which matters while you are away.
- **Its own stop works without Eileen**: Stop in its window, or Escape twice within a second with
  the cursor outside its text box. Moving the mouse can pause it, "but some actions may continue".
- **Ending its program** may close the ChatGPT app and the other chats in it (D97; OpenAI's pages do
  not say), so Eileen is to press Stop first and to end the program only when it does not see
  Skydive stop. That includes a stop so early that Eileen has not yet seen it begin: it looks idle
  then, but could still start.
- **"Stopped" rests on what Eileen can see.** Several times a second it is to look whether Skydive has
  a task in hand and whether its program is there, and to believe that Skydive stopped once its looks
  have agreed for half a second that there is no task or no program. A paused task counts as work, and
  so does a look that cannot tell. But if Skydive looked idle, or was gone, for longer than that in
  the middle of a task and then went on by itself, Eileen would be wrong about it.
- **Its actions cannot go through Eileen's tools**, where Eileen's checks sit. The pages describe no
  way for another program to take part. If a driver ever offers one, rows 1 to 4 could change;
  nothing plans that yet.
- **Eileen would see results, not intentions.** It can list the windows and files that changed. A
  message sent from a browser tab may leave nothing for it to see.

## When an agent you started uses Eileen's tools

This is planned too (decision
[D105](DECISIONS.md#d105-an-outside-agent-the-user-connects-may-use-eileens-desktop-and-app-tools-under-eileens-own-controls),
BUILD.md section 2.19). It is no handoff: you work in Codex or Claude Code yourself and let it borrow
Eileen's tools, once you have said yes to that agent. With that yes it can open apps and pages and
arrange your windows, and it sees your windows' titles and the sites open in them, which go to its
maker. Reading the screen, clicking and typing take a second yes.

- **What it does with Eileen's tools** is to be checked, asked about and recorded as Eileen's own
  actions are. When you allow everything for a while, that covers this agent only if you name it.
- **What it does by its own means**, such as its own commands and file changes, Eileen neither sees
  nor stops.
- **"Stop" is to reach it as well**, in two steps. Eileen closes its tools at once to every agent
  that called for one in the last ten minutes, a call it refused included. Then it tells the agent
  itself, as you would: it presses Stop in its window or writes "stop" in its chat. A plain "stop"
  tells only an agent that has a call running or made one in the last minute and, while something
  else is playing, only if you also say Eileen's name. "Stop Codex" always does both.
- **It may still go on.** Eileen never types in a terminal, so an agent there learns of the stop only
  when its next call is refused. Eileen never ends the agent's program, and tells you when it could
  not reach it.

## Proof

### Built, and the tests that hold it

- **1.** `eileen-core::tests::jobs::hooks_pass_only_file_tools_in_the_job_folder_and_never_allow`.
  No answer in time is a refusal
  (`eileen-runtime::loopback::server::tests::a_worker_s_pre_tool_use_with_no_decision_in_time_is_denied`).
  A claude CLI too old to block when the check itself fails is ended before its first action
  (`eileen-harness::worker::claude::tests::a_cli_whose_guard_may_fail_open_is_never_bound`).
- **2.** A shell command is refused, and so is every tool that is not a file tool
  (`eileen-core::tests::jobs::hooks_pass_only_file_tools_in_the_job_folder_and_never_allow`).
  Nothing Eileen can answer to the CLI's check says "allow"
  (`eileen-runtime::loopback::tests::the_guard_s_replies_are_the_recorded_shapes_and_never_allow`).
  A job at work stops once Claude bills usage credits for it, and goes on with your yes or when your
  plan's limit resets (`eileen-core::tests::job_credits::a_running_job_stops_at_once_and_goes_on_with_the_yes`).
  The step that told Eileen is already billed.
- **3.** `eileen-core::tests::jobs::hooks_pass_only_file_tools_in_the_job_folder_and_never_allow`.
  A path that could be read two ways counts as the stricter one
  (`eileen-runtime::paths::tests::a_doubtful_spelling_takes_the_stricter_class`). A job gets a new
  folder even when you name a project
  (`eileen-core::tests::jobs::a_coding_job_works_in_its_own_folder_whatever_repository_the_brain_names`).
  On a Mac Eileen cannot place a path yet, so there every action is refused.
- **4.** `eileen-core::tests::jobs::hooks_pass_only_file_tools_in_the_job_folder_and_never_allow`,
  and the ones that recognise a credential file
  (`eileen-runtime::paths::tests::the_classes_go_in_section_2_12s_order_on_the_final_path`,
  `eileen-runtime::paths::tests::linux::a_linux_path_takes_the_first_class_of_section_2_12_that_holds_it`).
  Of the variables in your environment, those of AI makers and AWS, GitHub's two tokens and any whose
  name ends in `_API_KEY`, `_TOKEN` or `_SECRET` do not reach a job, and neither do a few that would
  change what a command does, such as `CDPATH` and `GIT_DIR`. Any other does: a password, or a key
  named `STRIPE_SECRET_KEY`, for example
  (`eileen-harness::session::tests::the_worker_environment_drops_the_denylist_and_keeps_the_pass_through_list`).
- **5.** What nobody addressed to Eileen, and what a job itself asks for, starts and changes no job
  (`eileen-core::tests::jobs::a_dispatch_from_an_ambient_turn_is_refused_whatever_it_claims`,
  `eileen-core::tests::refusals::jobs_control_from_an_ambient_turn_or_a_worker_is_refused`).
  Going on to answer with usage credits, which Claude bills once your plan's limit is used up, takes
  a yes by voice, a key or a real click, and nothing a program sends as text or as a click counts
  (`eileen-core::tests::credits::answers::a_click_and_the_key_count_and_what_a_program_sends_does_not`).
  Eileen does not check whose voice it hears: anyone who speaks to it counts as you.
- **6.** `eileen-core::tests::jobs::cancel_ends_the_job_with_no_announcement` and
  `eileen-harness::worker::claude::tests::cancel_kills_a_session_that_a_dropped_call_left_waiting_for_its_own_exit`.
  For what runs under it, `eileen-supervisor::tests::killing_the_job_kills_the_grandchild` on Windows
  and `eileen-supervisor::tests::linux::tree::dropping_the_child_ends_what_runs_below_it_in_other_sessions`
  on Linux. Missed today: on Linux, a process that has left the job's group and lost its parent, or
  one past the first 256; on a Mac, any that has left the group. No job may run a command yet, so
  this matters once one can.
- **9.** On Linux the job's own program ends
  (`eileen-supervisor::tests::linux::a_child_dies_with_the_process_that_spawned_it`); one it had
  started may not, after a crash of Eileen. On Windows the system ends everything in the job
  together with Eileen, and the nearest test drops the job instead
  (`eileen-supervisor::tests::jobs::win::a_caller_check_finds_a_child_in_its_job_and_its_job_dies_with_it`).
- **12.** `eileen-core::tests::jobs::a_completed_job_is_announced_once_after_a_second_of_quiet`.

### Not built, and where it is planned

- **Asking Eileen for anything**, without which nobody can use the rest: a normal run now runs
  the real speech engines (`eileen-speech::it::core::the_speech_process_hears_and_speaks_for_the_core_that_started_it`),
  and hears speech, on a Mac too, where a run started in a terminal asks macOS for the microphone
  once (`eileen-cli::wiring::sound::tests::a_run_started_at_a_terminal_asks_once_before_the_microphone_opens_and_says_why`),
  but `eileen say` answers that it is not built yet
  (`eileen-cli::it::commands::every_command_of_section_3_5_says_not_built_yet`).
- **A screen driver, every row**: D97 and [BUILD.md](BUILD.md) sections 2.18 and 6.16. The rules for
  its stop and its end are written and tested, but nothing in Eileen uses them yet
  (`eileen-core::handoff::tests::a_stop_reaches_every_handoff_in_its_step`,
  `eileen-core::handoff::tests::a_driver_that_ignores_the_request_has_its_processes_ended_after_2_seconds`,
  `eileen-core::handoff::tests::a_driver_that_refuses_to_exit_is_reported_and_keeps_its_desktop`,
  `eileen-core::handoff::tests::two_drivers_never_share_a_desktop`). They also hold in every order of
  events that a simulated driver can produce, a quarter of a second at a time
  (`eileen-sim::it::handoff::every_state_of_a_handoff_keeps_invariant_17`). Not there yet:
  `crates/eileen-contracts/src/handoff.rs`, `scenarios/handoff`.
- **An agent you started, all of it**: D105 and BUILD.md sections 2.19 and 6.17. The rules for who
  is let in, what waits for your yes and what a stop does are written and tested, but nothing in
  Eileen uses them yet (`eileen-core::guest::tests::connect::only_a_yes_connects_an_agent`,
  `eileen-core::guest::tests::connect::only_what_can_approve_answers_a_question`,
  `eileen-core::guest::tests::calls::a_consequential_action_is_asked_about_each_time`,
  `eileen-core::guest::tests::stop::a_stop_reaches_the_agents_whose_job_is_open`,
  `eileen-core::guest::tests::stop::a_stop_reaches_an_agent_of_which_every_call_was_refused`,
  `eileen-core::guest::tests::stop::a_stop_reaches_a_call_that_the_core_is_still_finding_out_about`,
  `eileen-core::guest::tests::stop::a_stop_that_names_no_agent_tells_those_at_work`,
  `eileen-core::it::one_stop::one_stop_reaches_a_screen_driver_and_an_outside_agent_in_its_step`).
  They also hold in every order of events that one or two simulated agents and their user can
  produce in thirteen scenes, such as a stop in the middle of a call
  (`eileen-sim::it::guest::a_stop_closes_the_tools_and_tells_the_agent_once`), and in long random
  runs. Not there yet: `scenarios/guest`.
- **Another coding AI, every row**: D104 and BUILD.md section 2.12, and D103 and D106 for your notes.
  Only Claude can take a job (`eileen-harness::tests::only_the_claude_route_has_a_worker_driver`).
- **2 and 5, asking first**: BUILD.md sections 2.5 and 2.12.
- **7 and 8**: BUILD.md section 2.6.
- **6 and 9, the gaps**: [LINUX.md](LINUX.md) section 5 and [MACOS.md](MACOS.md) section 5.
- **10**: BUILD.md section 2.5. An "undo" is refused today
  (`eileen-core::tests::refusals::each_control_refusal_has_its_sentence`).
- **11**: BUILD.md section 2.10, under capture and receipts.

## Keeping this page true

A pull request that builds, changes or removes a control listed here changes this page too. A row
turns from planned to built only when a test on `main` holds it, and the test is named above.
`cargo xtask pr-meta` fails a pull request that takes away a test named here, that marks a control as
built and names no test for it, or that adds what the page still lists as not there yet. The rest
takes a reader. An entry under "Built" starts with its row, for Eileen's own job, or with its row and
the column's name, as in **6, a screen driver.** Last
checked against the code on 2026-12-24, at 105a2b3.
