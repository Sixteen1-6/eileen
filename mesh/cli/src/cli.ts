#!/usr/bin/env node
import './lib/connectWait.js'
import './config/startHome.js'
import './config/loadEnv.js'
import { runDevicesCommand, runDialWatch, type DevicesClientDeps } from './devices/client.js'
import { fingerprint as e2eeCoreFingerprint, b64d as e2eeCoreDecode } from './lib/e2ee/core.js'
/** Local machine adapter. */

import { readFileSync, readdirSync, writeSync, mkdirSync, openSync, existsSync } from 'fs'
import { dirname, join, resolve } from 'path'
import { fileURLToPath } from 'url'
import { spawn } from 'child_process'
import { createInterface, emitKeypressEvents } from 'readline'
import { hostname, release } from 'os'
import { env } from './config/env.js'
import { VERSION } from './version.js'
import { runCoreInForeground } from './core/main.js'
import { startCoreProcess } from './coreProcess.js'
import { backendHttpBase } from './lib/backendHttpBase.js'
import { requestJson, controlPlaneAuth } from './lib/controlPlane.js'
import { LEGACY_LOG_FILE, MACHINE_NAME_FILE, tildify, computerId, thisDeviceLabel, DAEMON_LOG_FILE, HARNESSD_STATUS_FILE, daemonPort, failForegroundStart, isAlive, readPid } from './lib/daemonState.js'
import { onError } from './lib/commandFailure.js'
import { LocalPathRefused, refusedPath } from './config/localPath.js'
import { ComputerIdUnreadable } from './lib/computerIdentity.js'
import { START_READ_MS, daemonCame, notWorkingLines, startExitCode } from './lib/startReport.js'
import { daemonUnreachableText, sandboxed, startRefusalText } from './lib/unreachable.js'
import { BIND_WAIT_MS, connectFailure, daemonSpawnOptions, defaultLaunchDeps, waitForBind } from './lib/daemonLaunch.js'
import { ensureUtf8Locale } from './lib/childLocale.js'
import { collectBundleFacts, runCommand } from './lib/logBundleFacts.js'
import { logsExportCommand } from './lib/logsExportCommand.js'

import { registry } from './lib/registry.js'
import { readSafeModeMarker } from './lib/daemonSafeMode.js'
import { SpawnLockBusyError, describeSpawnLockFailure, describeSpawnLockOwner, readSpawnLockOwner, withSpawnLock } from './lib/daemonSpawnLock.js'
import { stopDaemonOrExit } from './lib/daemonStop.js'
import { isDaemonRunning, settlePidFile } from './lib/pidFileSettle.js'
import { AT_LOGON_FLAG, clearTaskStopped, installedPlatform, launchMaster, osDaemonUnit, platformDaemonDeps, serviceDefinition, startThroughTask, startUnderPlatform, taskStoppedThisBoot, waitForMaster } from './lib/platformDaemon.js'
import { processIfDownDeps, releaseAbandonedLock, runningDaemon, startIfDown } from './lib/startIfDown.js'
import { isInstalledCopy } from './lib/installedCopy.js'
import { askRuntimePort, readCgroup, takeRuntimeBack } from './lib/osUnitTakeover.js'
import { serviceCommand, serviceCommandDeps } from './lib/serviceCommand.js'
import { infoBlockFooter } from './lib/infoBlockFooter.js'
import { readMoveRecord } from './homeMove/record.js'
import { moveStatusLine } from './homeMove/statusLine.js'
import { flashCommand } from './lib/flash.js'
import { AUTH_DIR, readAuthSession, type AuthSession } from './lib/authSession.js'
import { AuthSessionManager } from './lib/authRefresh.js'
import { passThroughToGridLogout } from './lib/gridLogout.js'
import { gridExec } from './lib/gridExec.js'
import { ENGINE_CLI_COMMANDS, PROCESS_ENGINES } from './lib/engineBin.js'
import { SESSION_SEARCH_FILE, searchCommand } from './lib/sessionSearch/command.js'
import { dshCommand, dshUsage } from './dsh/command.js'
import { ApiConnections } from './lib/apiConnections.js'
import { apiCommand, apiUsage } from './lib/apiCommand.js'
import { connectionsCommand, connectionsUsage } from './lib/connectors/command.js'
// Static, not import(): --help prints DEVICE_USAGE, so the module loads at start anyway, and the core and services never load cli.ts.
import { DEVICE_USAGE, runDeviceCommand } from './deviceClaude/command.js'
import { EYE_USAGE, runEye } from './eye/command.js'
import { writeStdoutLine } from './deviceClaude/inboxCommand.js'
import { vscodeExtensionDeps } from './devices/vscodeExtension.js'
import { carriedClaudePlugin, claudeRun, claudeRunIn } from './devices/claudePlugin.js'
import { codexInstalled, codexRunIn } from './devices/codexPlugin.js'
import { orcaHomesDeps, readOrcaHomes } from './devices/orcaHomes.js'
import { orcaPluginRun } from './devices/orcaPlugin.js'
import { remoteCommand } from './remoteCommand.js'
import { tuiCommand } from './tui/index.js'
import { machineChoices, newCommand, type MachineRow, type NewMachine } from './lib/newCommand.js'
import { WebSocket as NewCommandSocket } from 'ws'
import { describeMasterStatus, readStatusFile } from './harnessd/master.js'
import { namedNode } from './harnessd/processName.js'
import { probeThisMaster, startMaster, startMasterInForeground } from './masterProcess.js'
import { startServiceProcess } from './serviceProcess.js'
import { askDataFolderServer, isLocalSocketName, localSocketPath, refuseServedDataFolder, shortSocketFolder, servedFolderDeps } from './lib/localSocket.js'
import { nodeRow, readNodeStatus, type NodeStatus } from './lib/nodeStatus.js'
import { legacyDaemonStatus, localDaemonCall, localDaemonStatus } from './lib/daemonEndpoint.js'
import { commandProcessTable } from './lib/windows/commandProcessTable.js'
import { PipeUnproven } from './lib/windows/pipeClient.js'
import { PTY_PROTOCOL } from './lib/ptyHost/protocol.js'
import { runAutonomousDeviceCommand } from './lib/autonomous-device/command.js'
import { E2eeStore, identitySpent, peekIdentityPub, REMOTE_PASSWORD_NOT_DELETED } from './lib/e2ee/store.js'
import { deleteHeld, errnoOf, SecretNotDeleted } from './lib/deleteSecretFile.js'
import { confirmsRemoval, deviceRegistration, deviceStatusValue, formatDeviceDetail, formatDeviceHistory, formatDeviceList, logOrder, removeConfirmation } from './lib/e2ee/deviceDisplay.js'
import { b64e } from './lib/e2ee/core.js'
import { MachinePeerStore } from './lib/e2ee/machinePeers.js'
import { connectWithPassword, type PwConnectProgress } from './lib/e2ee/relayClient.js'
import type { LinkedPeer } from './lib/e2ee/manager.js'
import { DeviceLogStore } from './lib/e2ee/deviceLogStore.js'
import { StateFileUnreadable } from './lib/secureState.js'
import { unreadableTrustLines } from './lib/trustFiles.js'
import { TrustGroupStore } from './lib/e2ee/trustGroup.js'
import { managedNodePath } from './lib/nodeRuntime.js'
import { ensureHnLauncher, ensureLauncher, ensureLauncherLine } from './lib/launchers.js'
import { ensureManagedGrid, ensureManagedRuntime } from './lib/runtimeInstall.js'
// Before ANY child is spawned: on Linux an absent locale makes tmux and ps mangle their output,
// which silently costs the daemon every pane it would have discovered. See lib/childLocale.ts.
ensureUtf8Locale()
import { errorKind, prepareLogFile, ts } from './lib/log.js'
import { narrowOwnEnvironment, startEnvLine } from './lib/startEnvironment.js'


// Daemon stdout/stderr. Capped at LOG_MAX_BYTES — see prepareLogFile/trimLogFile in lib/log.ts.
const LOG_FILE = DAEMON_LOG_FILE


/** `harness start --help`: the start options alone (`harness --help` lists them among the rest). */
const START_HELP = `harness start — start the Harness daemon on this computer

Usage: harness start [options]

  -f, --foreground       run the daemon in the FOREGROUND (for a supervisor; logs to stdout)
  --repair               also re-verify the managed Node runtime and repoint the launcher at it
  --if-down              start only if it is not running, \`harness stop\` has not stopped it and
                         \`harness flash\` or \`harness uninstall\` is not at work (what Windows's
                         scheduled task and the Harness Device app run; quiet otherwise)
  --at-logon             with --if-down: the sign-in task's start, first forgets a \`harness stop\`
  --restart              stop the daemon that is running for this data folder and start it over
                         (without it, a running daemon is never replaced by a start that has no
                         sign-in of its own)
  --device-dump[=<file>] record every frame to/from the paired Autonomous device, decrypted
  -h, --help             print this and exit; nothing is started

The data folder is ~/.harness/cli/data under the HOME this runs with (or ADAPTER_DATA_DIR).`

function usage(exitCode = 0): never {
  // An agent is pointed to its own help first (agentClient/help.ts); one that asks gets it before the rest.
  console.log(helpFor(process.env, `harness v${VERSION} — connect this computer to your machine

Agents — after "harness start", run the vendor CLI directly inside tmux. Harness discovers supported
top-level processes automatically; it does not launch them or change their permission flags:
${PROCESS_ENGINES.map((engine) => `  ${ENGINE_CLI_COMMANDS[engine]}`).join('\n')}
A launcher that hands the pane to one of these works the same — "ori claude" is a Claude Code agent.
An agent can start, wait for, read and close other agents here: harness new, wait, show and close below, or
harness mcp. Starting is off until the person turns it on: Settings ▸ Experimental, or harness settings
agents-start-agents on.

Machine:
  harness start                start the adapter on this computer
  harness start -f             run the daemon in the FOREGROUND (for a supervisor; logs to stdout): harnessd's
                               master, as launchd and systemd run it, its core and services its children
  harness start --device-dump[=<file>]
                               record every frame to/from the paired Autonomous device, decrypted, as
                               JSON lines (default ~/.harness/logs/device-dump-<time>.jsonl). Contains
                               prompts and answers in the clear — diagnostics only. Stop the daemon first.
  harness start --repair       also re-verify the managed Node runtime and repoint the launcher at it
                               (normally done once by the installer; use this if a start fails because
                               the launcher points at a Node that no longer runs)
  harness start --restart      stop the daemon that is running and start it over (a start with no sign-in of its own
                               never replaces a running daemon without it)
  harness start --help         the start options; starts nothing
  harness start --if-down      start the daemon only if it is not running, \`harness stop\` has not stopped it
                               since the computer started and \`harness flash\` or \`harness uninstall\` is not at
                               work (what Windows's scheduled task and the Harness Device app run; quiet otherwise).
                               --at-logon (the sign-in task's start) first forgets a \`harness stop\`
  harness stop                 stop the background adapter
  harness reset                stop the adapter and clear local CLI state
  harness uninstall            remove Harness from this computer: harnesses, daemon, hooks, PATH and ~/.harness
                               (asks first; --yes skips it, --keep-data keeps your sign-in and history)
  harness status               show whether it's running (+ version)
  harness service install      run the daemon under launchd (macOS) or systemd (Linux): it starts at login and comes
                               back if it dies. On Windows, Task Scheduler starts it when you sign in, and again
                               within 5 minutes if it stops. \`harness start\` and \`harness stop\` then go through
                               it (opt-in)
  harness service uninstall    undo that: the daemon goes back to \`harness start\`
  harness service status       what launchd, systemd or Task Scheduler has registered, and whether it runs (--json)
  harness logs export          zip the last 7 days of logs (app, CLI, dial, daemon) to the Desktop
  harness hooks hermes         the hook entries to add by hand to a Hermes config.yaml that has its own \`hooks:\`
  harness tui                  all of Harness in this terminal: tabs, panes, every machine (⌥O ⌥P ⌥N)
  harness new [agent] [--machine <name>] [folder|name] [-- task]
                               make a harness from a shell: \`harness new\` is claude here; see \`harness new -h\`
  harness ensure <openclaw|hermes> --name <n> --program-token-file <p> --json
                               a program's own harness, kept across its tasks: live, resumed or new
  harness machines             list the machines on this account (this computer's is marked)
  harness search <words>       find the conversation on this computer that said them: every turn of
                               every harness, live or stopped (--limit=N, --json)
  harness send <name> "text"   from an agent's pane: message a harness of your account (Agent Messages,
                               Settings ▸ Experimental); \`harness send\` alone lists them
  harness keys <name> <key>... press Enter, Esc, an arrow, Tab or a digit in another harness of your
                               account; \`harness keys --help\` lists them
  harness whoami               who you are to Harness: which agent, which machine, whether you may start harnesses
  harness ps [--all]           the harnesses here: state, who started each, what each is about
  harness show <name>          a harness's state and last turn: what it was asked and what it answered;
                               a Name-xxxx reaches any harness of your account (Agent Messages)
  harness wait <name>[,<name>] wait until they stop working (--any, --timeout 30m); exit 3 = needs the person
  harness watch <name>         follow a harness: a line (--json: an object) each time it changes, until it stops
  harness close <name> [--now] save a harness's screen and stop it; an agent closes only what it started
  harness delete <name>        stop a harness and erase its conversation and what Harness kept of it
  harness tell <name> -- <w>   from an agent's pane: more work for a harness it started (agents-tell-agents)
  harness goal open|done|list  Hachi's goals: the one its harnesses are started for (new --goal), and when it is done
  harness reply <name> -- <w>  say words to a cloud harness (Devin Cloud, Cursor Cloud, Fo): its answer or what next
  harness route [--send] -- <w>  which harness words belong to, or new work; --send types them into an idle one (programs-reply)
  harness resume <name>        open a closed harness again, with its conversation, for a program to reply to (programs-reply)
                               new, ps, show, wait, watch, tell, reply, route, resume and close take --machine <name> for another of your
                               machines: \`harness show --machine office x\`
  harness mcp                  the agent verbs as an MCP server on stdin/stdout, for agents that use MCP
  harness help agents          the agent commands, states, exit codes and rules on one screen
  harness settings [<name> on|off]  what agents may do (agents-start-agents, agents-tell-agents, pull-request-line, agent-messages): your account's experiments in Settings ▸ Experimental, each off by default
  harness mcp-servers [add|remove]  local MCP servers (a paired lamp's lamp-mcp) for the agents Harness starts here: yours alone to change
  harness computer-use [on|off]  Harness OS: browser (Playwright) and desktop tools for agents to try what they build; off until you turn them on
  harness machines delete <id> remove ANOTHER machine (refuses this one)
  harness machines engines <machine> [--engine E]… [--json]
                               ask another of your machines now which engines it has: installed, signed in, first prompt
  harness e2e plan             which coding tools have a new version out (the grid-switch e2e trigger)
  harness e2e grid-switch      move a fresh agent subscription -> grid -> back home with its tool + MCP; leaves a review bundle
  harness remote               from a Harness terminal tile: open a terminal on another of your machines and move this tile to it
  harness version              print the installed version (v${VERSION})
  harness flash [flags]        re-flash a plugged-in circle device over USB. Flags go straight to the
                               flasher: --detect-only, --port, --version, --yes, --erase-nvs

Grid (the fleet of AI engines the \`grid\` CLI serves — needs \`grid\` on PATH):
  harness grid logout [flags]  sign out of your grid — the whole of \`grid logout\`, which stops what
                               this box is serving BEFORE deleting anything. Flags go straight to it:
                               --force signs out over a serve child it could not confirm stopped
  harness grid env <grid>      print <grid>'s relay address and key as shell exports, for
                               eval "$(harness grid env <grid>)" — through the harness's own \`grid\`

${dshUsage()}

${apiUsage}

${connectionsUsage}

${DEVICE_USAGE}

Harness Eye:
  ${EYE_USAGE}

Browser end-to-end encryption:
  harness autonomous-device <command>     pair/status/list/revoke an Autonomous device; addon state/propose/proposal
  harness pair <code>          pair a BROWSER (code shown on the machine page)
  harness pairings             list paired clients
  harness unpair <#|fp>        unpair one browser (by list number or fingerprint)
  harness unpair --all         unpair every browser

Machine-to-machine linking (lets this machine's relay reach ANOTHER of your machines with the CLI,
not the app, terminating E2EE). A machine's remote password is persistent — set once, reused for
every future connect, until you change or clear it:
  harness remote-password set   set/rotate this machine's persistent remote password
  harness remote-password status   show whether one is set, and its fingerprint
  harness remote-password clear   remove this machine's remote password
  harness link connect <id>    join a machine using ITS remote password (fully automatic)
                               (--name=<label> names the machine in messages instead of its id)
  harness link list            list machines this one has linked
  harness link unlink <id>     remove a linked machine's trust
  harness group list           machines and phones that trust each other through links: link one
                               machine and every member reaches it both ways, no more passwords
  harness group sync           compare with every reachable member now (it also happens on its own)
  harness group remove <id>    drop a member (machine id, # or fingerprint) from every member
  harness devices list         the account's devices — signing in on one is what makes the others trust
                               it; a device you do not recognise is someone else signed in as you
  harness devices show <#|fp>  one device in full: its key code and how to check it on that device
  harness devices remove <fp>  take a device out of the account on every device, by key code (or its
                               first 4+ characters); a # or a shorter start asks first, --yes skips it
  harness devices history      every device added to or removed from the account, newest first, as this
                               machine verified it (--json for the rows)
  harness devices dismiss [<#|fp>]  mark every new device as seen here, or say one is yours — your
                               other devices then stop showing it as new too
  harness devices rebaseline   the device list froze (the backend served one that does not match what
                               this machine verified): show what changed, --yes to trust it again
  (both \`remote-password set\` and \`link connect\` prompt for the password interactively, or read one
  line from stdin with --stdin; add --json for NDJSON output instead of the human-readable text)

  harness --help

This computer's id lives at ${tildify(env.ADAPTER_COMPUTER_ID_FILE)} and is created once. Nothing here
regenerates it — that is what keeps "harness start" reconnecting to the same machine instead of
making a new one. Deleting it (or ~/.harness) makes this look like a brand-new computer. On a box with
no durable home, a container or CI job, pin ADAPTER_COMPUTER_ID instead.

Env: BACKEND_WS_URL (${env.BACKEND_WS_URL}), WEB_URL (${env.WEB_URL}), ADAPTER_DATA_DIR,
     ADAPTER_COMPUTER_ID, CLAUDE_PROJECTS_DIR, PORT`))
  process.exit(exitCode)
}

/** The `supervisor` row: who keeps the daemon running when it is not `harness start`. */
function supervisorRow(platform: string): string {
  // Task Scheduler starts the master at logon and checks every five minutes; it does not run it (lib/startIfDown.ts).
  if (platform === 'taskscheduler') return 'Task Scheduler · starts it when you sign in to Windows, and again within 5 minutes if it stops (harness service status)'
  return `${platform} · starts at login, comes back if it dies (harness service status)`
}


/** The currently-running script — dist/cli.js when built, src/cli.ts under tsx. */
const SCRIPT_PATH = fileURLToPath(import.meta.url)
ensureLauncherLine(SCRIPT_PATH)
ensureHnLauncher(SCRIPT_PATH)


function thisDeviceFingerprint(create: boolean): string | null {
  try {
    const pub = create ? b64e(new E2eeStore().init().pub) : peekIdentityPub()
    return pub ? e2eeCoreFingerprint(e2eeCoreDecode(pub)) : null
  } catch { return null }
}

/** One line from standard input — the person at the terminal, or the app driving `--json`. */
function askLine(question: string): Promise<string> {
  return new Promise((resolve) => {
    const rl = createInterface({ input: process.stdin, ...(question ? { output: process.stdout } : {}) })
    let done = false
    const finish = (line: string): void => { if (done) return; done = true; rl.close(); resolve(line) }
    rl.on('close', () => finish(''))
    if (question) rl.question(question, finish)
    else rl.once('line', finish)
  })
}

async function gridLogoutCommand(args: string[]): Promise<void> {
  const outcome = await passThroughToGridLogout(args)
  // On the FIELD: both outcomes are truthy objects, and testing the object would read a missing
  // `grid` as a clean sign-out.
  if (outcome.ran === false) console.error(`\n  ✗ ${outcome.message}\n`)
  process.exitCode = outcome.exitCode
}

/**
 * `harness grid env <grid>` — `grid --remote info <grid> --env` through the harness's own `grid`, so a
 * shell can `eval` a grid's relay address and key with no `grid` of its own on PATH, or an older one
 * that refuses a resting grid: any OpenAI-compatible client can then call the grid's models.
 *
 * A passthrough like `grid logout`: the exports, the refusals and the exit code are `grid`'s. The key
 * goes to this process's stdout only — the explicit disclosure `info --env` exists for — never a log.
 */
async function gridEnvCommand(grid: string | undefined): Promise<void> {
  if (!grid?.trim() || grid.startsWith('-')) {
    console.error('Usage: harness grid env <grid>')
    process.exitCode = 2
    return
  }
  const result = await gridExec(['--remote', 'info', grid, '--env'])
  if (result.stdout) process.stdout.write(result.stdout)
  if (result.stderr) process.stderr.write(result.stderr)
  if (result.code === 'GRID_CLI_MISSING') console.error(`\n  ✗ ${result.message}\n`)
  process.exitCode = result.exitCode
}

/** This process is the scheduled task's `harness start --if-down` (Windows), which never forgets a `harness stop`. */
let startedByTheTask = false

/** `harness start` is the command: login, update and service uninstall start the daemon on their way. */
let startIsTheCommand = false

/**
 * Says what keeps the daemon `pid` from working, and exits; returns when it works, or is still starting after
 * `waitMs` (lib/startReport.ts). Only `harness start` fails by it: a command that starts the daemon on its way keeps
 * its own exit code.
 */
async function exitIfNotWorking(pid: number, waitMs: number): Promise<void> {
  const came = await daemonCame(pid, waitMs)
  if (came.works) return
  for (const line of notWorkingLines(came.reason, { platform: process.platform, log: LOG_FILE, tildify })) console.error(line)
  process.exit(startIsTheCommand ? startExitCode(came, process.stdout.isTTY === true) : 0)
}

/**
 * The pid of the daemon that runs, for `harness start`. On Windows the process table judges the pid file, with the
 * judge `--if-down` uses (lib/startIfDown.ts `runningDaemon`): Windows gives a freed pid to the next process quickly,
 * and a pid file whose pid is proven another process now does not count, so the start goes ahead instead of saying
 * "already running" about it; one that cannot be told counts as running. `underLock`: the caller holds the spawn lock,
 * and such a pid file is forgotten too. Outside the lock it is only judged: a start that holds the lock may write a
 * fresh pid file between the read and the remove. macOS and Linux: its liveness, as before.
 */
async function runningDaemonPid(underLock: boolean = false): Promise<number | null> {
  if (process.platform === 'win32') return runningDaemon(processIfDownDeps(process.platform, {}, { forget: underLock }))
  const pid = await settledPid()
  return pid && isAlive(pid) ? pid : null
}

/** The pid file's pid, once a pid file that cannot be read has been asked of the daemon or set aside
 *  (lib/pidFileSettle.ts). */
async function settledPid(): Promise<number | null> {
  await settlePidFile()
  return readPid()
}

/**
 * Start the adapter, with the saved SSO session when there is one. Missing credentials never open a
 * browser implicitly — and are no longer a refusal.
 *
 * ⚠️ **A DAEMON RUNS WITHOUT AN ACCOUNT.** Everything on this computer — discovery, terminals, hooks,
 * recaps, DSH, the cabled dial — is served by this process over the loopback and never touches the
 * backend. What an account adds is the OTHER machines (the relay, the link ceremony), the shared desk,
 * voice on the dial and the profile; those are bought at the moment they are reached for. Refusing to
 * start without one put a browser sign-in in front of every local thing the product does on day one.
 *
 * Signed out, the identity is this computer's durable id (`computerId()`, minted before any account and
 * the very value the backend binds a machine to at login) — so a later sign-in ADOPTS this machine
 * rather than replacing it.
 */
async function startCommand(foreground: boolean, repair: boolean = false, ifDown: boolean = false, atLogon: boolean = false, restart: boolean = false): Promise<void> {
  startIsTheCommand = true
  // The scheduled task's start (Windows, lib/startIfDown.ts): nothing to do is the usual answer, and it is quiet. The
  // logon task's (`--at-logon`) forgets a `harness stop` first; the five-minute task's honours it.
  if (ifDown) {
    const decision = await startIfDown(processIfDownDeps(), { atLogon })
    if (!decision.start) { console.log(`harness start --if-down: ${decision.why} — nothing to do`); process.exit(0) }
    startedByTheTask = true
  } else if (process.platform === 'win32') {
    // Any `harness start` but the task's own is a person asking for the daemon: a `harness stop` written down earlier
    // (harnessd/platform.ts TASK_STOPPED_FILE) is forgotten, even when the daemon turns out to run already.
    clearTaskStopped()
  }
  const session = readAuthSession()
  // The session file is the ONLY thing `start` needs. It used to pull the newest bundle and resolve
  // this computer's machine against the backend before launching — so a computer that could not reach
  // the backend could not start its daemon at all (a black-holed link hung here forever, and the
  // desktop app, which spawns this command when the port is silent, hung on "Starting local service…"
  // with it). Both now belong to the daemon: it updates itself on its own tick (startSelfUpdater) and
  // it dials, retries and serves the cached machine list until the backend answers. `harness update`
  // remains for an update on demand.
  if (!foreground) {
    // A daemon that is already up is left ALONE. The desktop app re-runs `harness start` whenever its
    // 400ms probe misreads a busy daemon as down; `spawnDaemon` repeats this check under the lock, for
    // the daemon that comes up while we are waiting our turn.
    const running = await runningDaemonPid()
    if (running) {
      // The task's start never stops a daemon: a stop here would write `harness stop`'s marker, and the task would
      // then leave the daemon down until the computer restarts (harnessd/platform.ts TASK_STOPPED_FILE).
      if (ifDown) { console.log(`harness start --if-down: it runs (pid ${running}) — nothing to do`); process.exit(0) }
      // Left alone only when it serves THIS sign-in. A daemon on another account — what a forced
      // login left behind whenever a start landed while its browser was open — is stopped here and
      // started over on the session that is on disk: "already running" is exactly what kept it
      // there, with `auth status` naming the new machine and the socket serving the old one. Asked
      // of the daemon itself; one that cannot answer (still booting, mid-update) is trusted as before.
      const serving = (await runningDaemonStatus())?.machineId
      // `--restart` is the person asking for it: stopped whatever it serves, and started over below.
      if (restart) {
        console.log(`machine running (pid ${running}) — restarting it (--restart)`)
        await stopDaemonOrExit()
      // Signed out, the daemon serves this computer under its own id and there is no account to be on
      // the wrong one of — `daemonIdentity` is the same answer `restartDaemonForIdentity` uses.
      } else if (!serving || servesThisSignIn(serving)) {
        // `--repair` still does its provisioning here: it touches the managed runtimes, never the
        // bundle, and the live daemon picks a grid laid down now up on its next resolve (see
        // repairManagedRuntimes). Without this, a new pin could only be followed by a restart.
        if (repair) await repairManagedRuntimes(false)
        await exitIfNotWorking(running, 0)
        console.log(`machine already running (pid ${running}) — it auto-reconnects.`)
        console.log('  check: harness status   ·   stop: harness stop')
        process.exit(0)
      } else if (!session) {
        // Nothing on disk says this daemon is on the wrong account: this start has only its own computer id, which a
        // run under another HOME always differs from. A daemon is never replaced on that evidence.
        console.error(`machine already running (pid ${running}) as another account — not replacing it: this start has no sign-in of its own.`)
        console.error('  check: harness status   ·   replace it: harness start --restart')
        process.exit(1)
      } else {
        console.log(`machine running (pid ${running}) as another account — restarting it on this sign-in`)
        await stopDaemonOrExit()
      }
    }
    // Windows, the task registered: it starts the master, as the task would at logon; not under the spawn lock,
    // which its own `harness start --if-down` takes (lib/platformDaemon.ts startThroughTask).
    if (!ifDown && installedPlatform() === 'taskscheduler') {
      // A pid file proven another process's is forgotten first, under the lock and only for that moment: the wait
      // below would take that process for the master the task started.
      const up = await withSpawnLock('start', () => runningDaemonPid(true)).catch(() => null)
      if (up) {
        await exitIfNotWorking(up, 0)
        console.log(`machine already running (pid ${up}) — it auto-reconnects.`)
        console.log('  check: harness status   ·   stop: harness stop')
        process.exit(0)
      }
      const started = await startThroughTask(serviceDefinition({ logFile: LOG_FILE }), { ...platformDaemonDeps(), lockHeld: () => readSpawnLockOwner() !== null })
      if (started.ok) return reportStarted(session, started.pid, 'taskscheduler')
      if (!started.direct) {
        console.error(`\n✗ ${started.detail}`)
        console.error(`  logs   ${tildify(LOG_FILE)}   ·   harness service status`)
        process.exit(1)
      }
      console.log(`  ${started.detail} — starting it directly`)
    }
    // Windows: a lock whose holder's pid was given to another process since would hold this start for the whole
    // wait and then fail it; it is released first, judged again as it goes (`--if-down` did this already).
    if (!ifDown && process.platform === 'win32') await releaseAbandonedLock(processIfDownDeps())
    await withSpawnLock('start', async () => {
      await launch(foreground, repair)
    }, {
      onWaiting: (owner) => console.log(`  the daemon is ${describeSpawnLockOwner(owner)} — waiting for it to finish…`),
    }).catch((error: unknown) => {
      // A sandbox refuses the spawn lock (EPERM): Harness may well be running, out of this shell's reach, and an
      // agent that read a stack trace here asked the person to let it start Harness (lib/unreachable.ts). With none
      // running, it is told to start Harness outside the sandbox rather than that Harness runs.
      const refusal = startRefusalText({ error, pid: readPid() })
      if (refusal) { console.error(`\n✗ ${refusal}\n`); process.exit(1) }
      if (!(error instanceof SpawnLockBusyError)) throw error
      console.error(`\n✗ Could not start: the daemon spawn lock is ${describeSpawnLockFailure(error)}.`)
      console.error('  check   harness status   ·   stop it   harness stop')
      process.exit(1)
    })
    return
  }
  await launch(foreground, repair)
}

/**
 * The id a daemon started right now would serve under: the account's machine when this computer is
 * signed in, its own durable computer id when it is not.
 *
 * One function because three callers must agree on it — `start` (is the running daemon the right one?),
 * `restartDaemonForIdentity` (must it be swapped?) and the daemon itself (what does it boot as?). They
 * disagreeing is how a window ends up asking a daemon for a machine it does not serve.
 */
function daemonIdentity(): string {
  return readAuthSession()?.machineId || computerId()
}

/** [daemonIdentity] for the commands that cannot go on without it: a failure ends the command, said as `onError` says
 *  it (most read it while making their arguments, outside the promise whose `catch` would). */
function wantedDaemonIdentity(): string {
  try { return daemonIdentity() } catch (error) { return onError(error) }
}

/** Whether a daemon that serves `machineId` serves this sign-in. A computer-id that cannot be read says nothing
 *  against it: that daemon is left to report the file itself. */
function servesThisSignIn(machineId: string): boolean {
  try {
    return machineId === daemonIdentity()
  } catch (error) {
    if (error instanceof ComputerIdUnreadable) return true
    throw error
  }
}

// ── info block ───────────────────────────────────────────────────────────────────────────────────

/**
 * The version of the daemon that is ACTUALLY running, asked of the daemon itself.
 *
 * `VERSION` is a constant baked into whichever bundle is doing the printing, and that is not always the
 * one running: `harness update` downloads a new build, spawns it, and then prints this block — all from
 * the OLD process — so the block announced the version it was replacing (`✓ installed v0.0.22` followed
 * by `version v0.0.20`). Every other row here is a fact about the daemon (pid, sessions, local api); this
 * makes the version one too. Falls back to the local constant when the daemon cannot be reached, which is
 * exactly the case where the printing process IS the only build there is.
 *
 * `machineId` is the machine the daemon's backend socket is serving — fixed for its lifetime, so it is
 * the one fact that tells a daemon on THIS sign-in from one left over from the previous account (see
 * startCommand). Null when the daemon does not say.
 */
async function runningDaemonStatus(): Promise<{
  version: string; sessions: number; machineId: string | null; connected: boolean
  backendUrl: string | null; autonomousEnv: string | null; signedIn: boolean | null
  dataDir: string | null; authDir: string | null; node: NodeStatus | null
} | null> {
  try {
    const body = await localDaemonStatus(env.ADAPTER_DATA_DIR, env.PORT)
      ?? await legacyDaemonStatus(daemonPort(), await settledPid(), computerId(), env.ADAPTER_DATA_DIR)
    if (!body) return null
    const status = body as {
      version?: unknown; sessions?: unknown; machineId?: unknown; connected?: unknown
      backendUrl?: unknown; autonomousEnv?: unknown; signedIn?: unknown; dataDir?: unknown; authDir?: unknown
    } | null
    const version = typeof status?.version === 'string' && status.version ? status.version : VERSION
    const sessions = Array.isArray(status?.sessions) ? status.sessions.length : 0
    const machineId = typeof status?.machineId === 'string' && status.machineId ? status.machineId : null
    // Missing on a daemon too old to report it — read as connected, as the desktop app does.
    const connected = status?.connected !== false
    return {
      version, sessions, machineId, connected,
      backendUrl: typeof status?.backendUrl === 'string' ? status.backendUrl : null,
      autonomousEnv: typeof status?.autonomousEnv === 'string' ? status.autonomousEnv : null,
      signedIn: typeof status?.signedIn === 'boolean' ? status.signedIn : null,
      dataDir: typeof status?.dataDir === 'string' ? status.dataDir : null,
      authDir: typeof status?.authDir === 'string' ? status.authDir : null,
      node: readNodeStatus(body),
    }
  } catch {
    return null
  }
}

async function runningDaemonVersion(): Promise<string> {
  return (await runningDaemonStatus())?.version ?? VERSION
}

// `status` is a definitive state — `launch` only prints this after "[backend] connected" (so it's
// "● connected", never a one-shot never-updating "connecting…"); `status` prints running/stopped.
function printInfoBlock(opts: {
  status: string; pid: number; machineId?: string; sessions: number; version: string
  /** The `device` row's text (this machine's key code and whether the account holds it); only `status` shows it. */
  device?: string
  /** The daemon's Node, as it reports it; `status` shows it, and an older daemon sends none. */
  node?: NodeStatus | null
  /** Who keeps the daemon running, when launchd or systemd does (`harness service install`). */
  supervisor?: string
  connection: { backendUrl: string | null; autonomousEnv: string | null; signedIn: boolean; dataDir: string | null; authDir: string | null }
}): void {
  const row = (k: string, v: string): string => `   ${k.padEnd(10)} ${v}`
  const rule = '  ' + '─'.repeat(37)
  console.log('')
  console.log('  machine · remote machine')
  console.log(rule)
  console.log(row('status', opts.status))
  // Display name mirrored from the backend by the daemon (machine_meta) — only shown when named.
  const machineName = ((): string => {
    try { return readFileSync(MACHINE_NAME_FILE, 'utf-8').trim() } catch { return '' }
  })()
  if (machineName) console.log(row('machine', machineName))
  if (opts.device) console.log(row('device', opts.device))
  console.log(row('version', `v${opts.version}`))
  if (opts.node) console.log(row('node', nodeRow(opts.node)))
  console.log(row('backend', opts.connection.signedIn ? opts.connection.backendUrl ?? 'unknown · daemon not answering' : 'local only'))
  console.log(row('account', opts.connection.autonomousEnv ?? 'unknown · older daemon'))
  if (opts.connection.dataDir) console.log(row('state', tildify(opts.connection.dataDir)))
  if (opts.connection.authDir) console.log(row('auth', tildify(opts.connection.authDir)))
  console.log(row('agents', `${opts.sessions} available`))
  console.log(row('pid', String(opts.pid)))
  if (opts.supervisor) console.log(row('supervisor', opts.supervisor))
  console.log(row('logs', tildify(LOG_FILE)))
  console.log(row('dial log', tildify(join(env.HARNESS_LOGS_DIR, 'dial-YYYYMMDD.log'))))
  // The daemon's loopback API, which scripts read (`/api/status`). It was the web dashboard's address
  // until that page went: nothing opened it.
  console.log(row('local api', `http://127.0.0.1:${daemonPort()}`))
  console.log(rule)
  const footer = infoBlockFooter(opts.status)
  if (footer) console.log(footer)
  console.log('')
}

/** The log-tail readiness classifier and the two-phase wait live in lib/daemonLaunch.ts — see there.
 *  `launchDeps` binds them to this process's log file and port. */
const launchDeps = defaultLaunchDeps(LOG_FILE, daemonPort())

// ── daemon start / stop / status ───────────────────────────────────────────────────────────────

/**
 * `--repair`'s provisioning, in the open: the managed Node runtime (and the launcher that names it),
 * then the managed grid. Returns the repaired Node, or null when there was nothing to repair.
 *
 * Called for the daemon a `start` is about to spawn — and for one that is ALREADY UP. The runtimes
 * live beside the bundle, not in it, and the daemon reads `current-grid` on every resolve, so a grid
 * laid down here is the one its next spawn runs, with no restart; the daemon's own call follows the
 * pin quietly on every start (runForeground), and this is where a person watches it happen. A
 * FOREGROUND start becomes the daemon itself and runForeground's own call prints to this same
 * terminal — once is enough, so the grid step is skipped there.
 */
async function repairManagedRuntimes(foreground: boolean): Promise<string | null> {
  const repaired = await ensureManagedRuntime((m) => console.log(m))
  if (repaired) ensureLauncher(repaired, (m) => console.log(m))
  if (!foreground) await ensureManagedGrid((m) => console.log(m))
  return repaired
}

/** Daemonize (or run inline), with the saved SSO session when there is one — see startCommand. */
async function launch(foreground: boolean, repair: boolean = false): Promise<void> {
  const session = readAuthSession()
  // The installer already provisioned the managed Node runtime and pointed the launcher at it, so a
  // normal start just reads what's there (cheap: no network, no download). `--repair` re-runs that
  // provisioning explicitly, for the rare machine whose launcher predates the managed runtime.
  let runtimeNode: string | null = managedNodePath()
  if (repair) {
    const repaired = await repairManagedRuntimes(foreground)
    if (repaired) runtimeNode = repaired
  }
  // Harness OS: run by harness-daemon.service, first take the runtime back from a daemon an older CLI
  // started outside the unit, or this start finds it taken and the unit restarts in vain (osUnitTakeover.ts).
  if (foreground && osDaemonUnit(process.platform, process.env)) {
    const socket = localSocketPath(env.ADAPTER_DATA_DIR, env.PORT)
    await takeRuntimeBack({
      who: async () => {
        const server = socket ? await askDataFolderServer(socket, 1_000) : 'none'
        return typeof server === 'object' ? server : askRuntimePort(daemonPort())
      },
      cgroupOf: readCgroup,
      alive: (pid) => isAlive(pid),
      signal: (pid, signal) => process.kill(pid, signal),
      sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
      now: () => Date.now(),
      log: (line) => console.log(line),
    })
  }
  // Foreground mode (a supervisor: launchd, systemd, a terminal) → harnessd's master in this process, as
  // launchd and systemd run it, the core its child. The core ran here on its own before, and a core with no
  // master must hand each update over itself (core/updateHandoff.ts). HARNESS_NO_MASTER=1 still runs the
  // core here alone, as `harness start` then spawns it.
  if (foreground && process.env.HARNESS_NO_MASTER !== '1') {
    // Beside a daemon that serves this data folder, leave at once and say so, as its core would have:
    // the master would start its services and a core only to see the core refused, and end with 0.
    await refuseServedDataFolder(localSocketPath(env.ADAPTER_DATA_DIR, env.PORT), 1_000, servedFolderDeps(env.ADAPTER_DATA_DIR, env.PORT))
    // This process becomes the daemon, so the shell's environment would be the daemon's and every child's: only the
    // allowlist stays, then HARNESS_ENV_FILE is read again, its variables having gone with the rest
    // (docs/plans/2026-11-17-daemon-minimal-env-design.md).
    console.log(`${ts()} ${narrowOwnEnvironment()}`)
    startMasterInForeground(SCRIPT_PATH)
    return
  }
  // …and a dev/tsx run (a .ts is not spawned detached): the core inline, on its own. A repo run never updates
  // itself (runForeground), so it has no update to hand over.
  if (foreground || SCRIPT_PATH.endsWith('.ts')) {
    // The same as the master's start above: the core runs in this process, a dev run's too (the design's decision 8).
    console.log(`${ts()} ${narrowOwnEnvironment()}`)
    if (!foreground) console.log('[cli] dev mode — running in the foreground (Ctrl-C to stop)')
    await runCoreInForeground(session, SCRIPT_PATH)
    return
  }

  // ONE spawner at a time. The desktop app re-runs `harness start` every few seconds while the daemon
  // looks down — which it does for the length of an update handoff, or of `harness update` — and a
  // second child racing the first for the fixed port is how an orphan ends up holding it. Waiting is
  // the right answer: when the holder finishes, the pid file names a live daemon and the check below
  // says "already running", which is exactly what the caller wanted to hear.
  try {
    await withSpawnLock('start', () => spawnDaemon(session, runtimeNode), {
      onWaiting: (owner) => console.log(`  the daemon is ${describeSpawnLockOwner(owner)} — waiting for it to finish…`),
    })
  } catch (error) {
    if (!(error instanceof SpawnLockBusyError)) throw error
    console.error(`\n✗ Could not start: the daemon spawn lock is ${describeSpawnLockFailure(error)}.`)
    console.error('  check   harness status   ·   stop it   harness stop')
    console.error(`  logs    ${tildify(LOG_FILE)}`)
    process.exit(1)
  }
}

/** The part of `launch` that runs under the spawn lock: check, spawn, wait for bind, wait for connect. */
async function spawnDaemon(session: AuthSession | null, runtimeNode: string | null): Promise<void> {
  // Under the spawn lock (launch): a pid file proven another process's is forgotten here.
  const running = await runningDaemonPid(true)
  if (running) {
    await exitIfNotWorking(running, 0)
    console.log(`machine already running (pid ${running}) — it auto-reconnects.`)
    console.log('  check: harness status   ·   stop: harness stop')
    process.exit(0)
  }

  mkdirSync(env.ADAPTER_DATA_DIR, { recursive: true, mode: 0o700 })
  prepareLogFile(LOG_FILE, LEGACY_LOG_FILE) // adopt an older name + enforce the cap before we tail from here
  const logOffset = existsSync(LOG_FILE) ? readFileSync(LOG_FILE).length : 0
  // Opted in to launchd or systemd (`harness service install`): the platform runs the master, and one
  // spawned here would be a second supervisor beside it (lib/platformDaemon.ts). Task Scheduler only starts it.
  const platform = installedPlatform()
  if (platform && platform !== 'taskscheduler') {
    const started = await startUnderPlatform(serviceDefinition({ logFile: LOG_FILE }))
    if (!started.ok) {
      const fail = connectFailure(launchDeps.readLogSlice(logOffset), daemonPort())
      console.error(`\n✗ ${fail?.detail ?? started.detail}`)
      console.error(`  logs   ${tildify(LOG_FILE)}   ·   harness service status`)
      process.exit(1)
    }
    return reportStarted(session, started.pid, platform)
  }
  // harnessd: a master that keeps the daemon's core running (harnessd/supervisor.ts). HARNESS_NO_MASTER=1
  // starts the core on its own, as before, for a machine where the master itself is in question.
  const entry = process.env.HARNESS_NO_MASTER === '1' ? '__run' : '__harnessd'
  if (process.platform === 'win32') {
    if (startedByTheTask) {
      // Asked again under the lock: a `harness stop` that held it while this start waited its turn wrote its stop down,
      // and the task must not undo it.
      if (taskStoppedThisBoot()) { console.log('harness start --if-down: `harness stop` stopped it meanwhile — nothing to do'); process.exit(0) }
    } else {
      // Any start but the task's own (a login, an update bringing it back) is the daemon wanted: a stop is forgotten.
      clearTaskStopped()
    }
    // The master starts through harness-launch.exe (lib/windows/launcher.ts), outside this terminal's job, so closing
    // it or an SSH session does not end it; the master writes its own log (masterProcess.ts). A build run from a
    // checkout is not what the launcher would start, and keeps the spawn below.
    if (entry === '__harnessd' && isInstalledCopy(SCRIPT_PATH, env.ADAPTER_CLI_DIR)) {
      // With none of HARNESSD_* (harnessd/AGENTS.md rule 11): an ordinary start passes none.
      const launched = await launchMaster()
      if (!launched.ok) {
        console.error(`\n✗ Harness could not start its daemon: ${launched.detail}`)
        console.error(`  logs   ${tildify(LOG_FILE)}`)
        process.exit(1)
      }
      const pid = await waitForMaster(platformDaemonDeps(), BIND_WAIT_MS)
      if (pid === null) {
        const fail = connectFailure(launchDeps.readLogSlice(logOffset), daemonPort())
        console.error(`\n✗ ${fail?.detail ?? `the daemon did not bind within ${BIND_WAIT_MS / 1000}s`}`)
        console.error(`  logs   ${tildify(LOG_FILE)}`)
        process.exit(1)
      }
      return reportStarted(session, pid)
    }
  }
  const logFd = openSync(LOG_FILE, 'a')
  // The daemon gets only the allowlist of the shell that ran this start, not this process's environment: another
  // program's session tokens would reach the daemon, its tmux server and every pane
  // (docs/plans/2026-11-17-daemon-minimal-env-design.md). Its log says how many were left out, never which.
  const options = daemonSpawnOptions(process.env, logFd)
  writeSync(logFd, `${ts()} ${startEnvLine(process.env, options.env)}\n`)
  // The daemon starts on the managed runtime straight away rather than inheriting this process's
  // interpreter and waiting for some later restart to adopt it.
  // Under its own name in Activity Monitor (harnessd/processName.ts) rather than `node`.
  const child = spawn(namedNode(runtimeNode ?? process.execPath, entry === '__run' ? 'harnessd-core' : 'harnessd', env.ADAPTER_RUNTIME_DIR), [SCRIPT_PATH, entry], options)
  let childExited = false
  child.on('exit', () => { childExited = true })
  child.on('error', () => { childExited = true })
  child.unref()

  // The pid file is NOT written here. The child claims it itself, once — and only once — it has bound
  // the control port (see runForeground); that claim is the bind signal waited on below. A spawner
  // writing it first meant a child that lost the port left a file naming a corpse.
  const bind = await waitForBind(child.pid ?? -1, () => childExited, BIND_WAIT_MS, launchDeps)
  if (bind !== 'bound') {
    const fail = connectFailure(launchDeps.readLogSlice(logOffset), daemonPort())
    if (bind === 'timeout') { try { if (child.pid) process.kill(child.pid, 'SIGTERM') } catch { /* ignore */ } }
    const detail = fail?.detail ?? (bind === 'exited' ? 'the daemon exited during startup' : `the daemon did not bind within ${BIND_WAIT_MS / 1000}s`)
    console.error(`\n✗ ${detail}`)
    console.error(`  logs   ${tildify(LOG_FILE)}`)
    process.exit(1)
  }

  return reportStarted(session, child.pid ?? 0)
}

/** What `harness start` says once the daemon it started is up, and its exit. `supervisor`: launchd, systemd or
 *  Task Scheduler started it (`harness service install`). */
async function reportStarted(session: AuthSession | null, pid: number, supervisor?: string): Promise<never> {
  await exitIfNotWorking(pid, START_READ_MS)
  // Bound is started. What the daemon does next — dial the backend, retry on its own backoff, sign
  // itself out on a 401, step aside on a 409 — is its own business and is logged by it; this command
  // used to sit here for up to ten seconds watching the log for "[backend] connected", and a computer
  // with no route to the backend paid all ten before hearing that its daemon was fine. `harness
  // status` says whether the link is up; the desktop app reads the same fact off `/api/status`.
  const daemonStatus = await runningDaemonStatus()
  printInfoBlock({
    // Signed out there is no backend leg to be connecting on, and saying there is would be a promise
    // about a handshake that is never attempted. The daemon is up and serving this computer.
    status: session
      ? '● started · connecting to the backend in the background'
      : '● started · this computer only (not signed in)',
    pid,
    supervisor: supervisor && supervisorRow(supervisor),
    machineId: session?.machineId,
    sessions: daemonStatus?.sessions ?? 0,
    version: daemonStatus?.version ?? VERSION,
    connection: {
      backendUrl: daemonStatus?.backendUrl ?? env.BACKEND_WS_URL,
      autonomousEnv: daemonStatus?.autonomousEnv ?? session?.autonomousEnv ?? env.AUTONOMOUS_ENV,
      signedIn: daemonStatus?.signedIn ?? session !== null,
      dataDir: daemonStatus?.dataDir ?? env.ADAPTER_DATA_DIR,
      authDir: daemonStatus?.authDir ?? AUTH_DIR,
    },
  })
  if (!session) {
    console.log('  Agents and terminals work here.')
  }
  process.exit(0)
}

/** `harness stop` — SIGTERM the background adapter, SIGKILL if it lingers (Windows: lib/daemonStop.ts `stopOnWindows`). */
async function stop(): Promise<void> {
  // Windows only: a process it could not confirm, or end, is left running; that is said, and it exits 1.
  const r = await stopDaemonOrExit()
  if (!r.pid) {
    console.log('machine is not running.')
    process.exit(0)
  }
  console.log(`machine stopped (pid ${r.pid}).`)
  process.exit(0)
}

function clearAdapterState(): void {
  const dataDir = resolve(env.ADAPTER_DATA_DIR)
  const cliDir = resolve(env.ADAPTER_CLI_DIR)
  const rmStateFiles = (dir: string): void => {
    for (const name of [
      'token',
      'adapter.pid',
      'adapter.spawn.lock',
      'harness.log',
      'machine.log', // pre-rename names — still cleared so a reset leaves nothing behind
      'adapter.log',
      // NOT 'computer-id' — it no longer lives here (config/env.ts keeps it at the product root,
      // above everything this function reaches) and it must not be cleared anyway. A reset that
      // changed this computer's identity would orphan its machine and mint a fresh one on the next
      // `harness login`, which is the opposite of "start over on the same box".
      'machine-name',
      'registry.json',
      'registry-boot',
      'agent-names.json',
      'summaries.json',
      'summary-scratch',
      'e2e',
      // The session search index (lib/sessionSearch/): rebuilt from the transcripts on the next start.
      SESSION_SEARCH_FILE,
      `${SESSION_SEARCH_FILE}-wal`,
      `${SESSION_SEARCH_FILE}-shm`,
    ]) {
      deleteHeld(join(dir, name), true)
    }
    // Private sockets and actual TCP port records — whichever configured ports have run here. Only a missing folder
    // is skipped: a record left behind is a failed reset, said by `resetCommand`.
    let names: string[] = []
    try { names = readdirSync(dir) } catch (error) { if (errnoOf(error) !== 'ENOENT') throw error }
    for (const name of names) {
      if (isLocalSocketName(name) || /^daemon-\d+\.json$/.test(name)) deleteHeld(join(dir, name), false)
    }
    // A folder too long for a socket keeps its sockets here.
    deleteHeld(shortSocketFolder(dir), true)
  }
  if (dataDir === cliDir) rmStateFiles(dataDir)
  else deleteHeld(dataDir, true)
  rmStateFiles(cliDir)
}

function keptSecret(remove: () => void): string | null {
  try {
    remove()
    return null
  } catch (error) {
    if (error instanceof SecretNotDeleted) return error.message
    throw error
  }
}

async function resetCommand(): Promise<void> {
  // Before anything is cleared: a pid file removed under a Harness still running leaves nothing able to stop it.
  const r = await stopDaemonOrExit()
  let stateKept: string | null = null
  try { clearAdapterState() } catch (error) { stateKept = `STATE_NOT_DELETED (${errnoOf(error)})` }
  if (stateKept) console.error(`\n  ✗ Local machine CLI state is still on this computer (${stateKept}). Run \`harness reset\` again.\n`)
  else console.log(`\n  ✓ Cleared local machine CLI state at ${tildify(env.ADAPTER_DATA_DIR)}.`)
  if (r.pid) console.log(`    Stopped adapter process ${r.pid}.`)
  if (stateKept) process.exit(1)
  console.log('\n  Start again with: harness start\n')
  process.exit(0)
}

/** One call to the running daemon's control API: over its Windows pipe when it has one, else localhost. Throws as `fetch` does when it is not up. */
function daemonRequest(method: 'GET' | 'POST', path: string, body?: unknown): Promise<Response> {
  return localDaemonCall(env.ADAPTER_DATA_DIR, env.PORT, method, path, body, { tcpPort: daemonPort() })
}

/** Call the running daemon's control API (`daemonRequest`). Exits with a friendly message if it's not up. */
async function daemonCall(method: 'GET' | 'POST', path: string, body?: unknown): Promise<{ res: Response; json: Record<string, unknown> }> {
  let res: Response
  try {
    res = await daemonRequest(method, path, body)
  } catch (error) {
    console.error(`\n  ✗ ${error instanceof PipeUnproven ? error.message : daemonUnreachableText((error as { cause?: unknown }).cause ?? error)}\n`)
    process.exit(1)
  }
  const json = (await res.json().catch(() => ({}))) as Record<string, unknown>
  return { res, json }
}

/** `harness pair <code>` — send a browser/device pairing code to the running daemon (localhost). */
async function pairCommand(code: string | undefined): Promise<void> {
  if (!code) {
    console.error('Usage: harness pair <code>   (the code is shown on the browser or device)')
    process.exit(1)
  }
  const { res, json } = await daemonCall('POST', '/api/pair', { code })
  const body = json as { label?: string; fingerprint?: string; error?: string }
  if (res.ok) {
    console.log(`\n  ✓ Paired  “${body.label ?? 'browser'}”`)
    console.log(`    fingerprint  ${body.fingerprint ?? '?'}   — verify it matches the browser\n`)
    process.exit(0)
  }
  const messages: Record<string, string> = {
    NO_INTENT: 'No browser or device is waiting to pair.',
    EXPIRED: 'That code expired. Use the fresh code shown on the browser or device.',
    CODE_MISMATCH: 'That code didn’t match. Use the fresh code shown on the browser or device.',
    BACKEND_DOWN: 'The adapter can’t reach the backend right now. Try again shortly.',
    RATE_LIMITED: 'Too many attempts. Wait a minute and try again.',
    BUSY: 'A pairing is already in progress.',
    TIMEOUT: 'The browser or device didn’t respond in time. Try again.',
    CANCELLED: 'Pairing was cancelled on the browser or device.',
    PAIRING_UNAVAILABLE: 'This adapter build does not support E2EE pairing.',
  }
  console.error(`\n  ✗ ${messages[body.error ?? ''] ?? `Pairing failed (${body.error ?? res.status}).`}\n`)
  process.exit(1)
}

/** `harness pairings` — list the browsers paired for end-to-end encryption. */
async function pairingsCommand(): Promise<void> {
  const { res, json } = await daemonCall('GET', '/api/pairs')
  if (!res.ok) { console.error(`\n  ✗ Could not list pairings (${json.error ?? res.status}).\n`); process.exit(1) }
  const pairs = (json.pairs ?? []) as Array<{ fingerprint: string; label: string; pairedAt: number; online: boolean }>
  if (!pairs.length) { console.log('\n  No browsers paired yet.\n  Open the agent page in a browser to get a pairing code.\n'); process.exit(0) }
  console.log('\n  Paired clients (end-to-end encrypted):\n')
  pairs.forEach((p, i) => {
    const when = new Date(p.pairedAt).toISOString().slice(0, 16).replace('T', ' ')
    console.log(`   ${String(i + 1).padStart(2)}. ${p.fingerprint}  ${p.online ? '● online ' : '○ offline'}  ${p.label}   (paired ${when})`)
  })
  console.log('\n  Unpair one:  harness unpair <#|fingerprint>     ·     Unpair all:  harness unpair --all\n')
  process.exit(0)
}

/** `harness unpair <#|fingerprint>` / `harness unpair --all` — revoke browser pairing(s). */
async function unpairCommand(id: string | undefined, all: boolean): Promise<void> {
  if (all) {
    const { res, json } = await daemonCall('POST', '/api/revoke-all')
    if (!res.ok) { console.error(`\n  ✗ Unpair-all failed (${json.error ?? res.status}).\n`); process.exit(1) }
    const count = Number(json.count ?? 0)
    console.log(`\n  ✓ Unpaired ${count} browser${count === 1 ? '' : 's'}.  Any open ones drop to the pairing screen.\n`)
    process.exit(0)
  }
  if (!id) { console.error('Usage: harness unpair <#|fingerprint>   |   harness unpair --all     (see: harness pairings)'); process.exit(1) }
  const { res, json } = await daemonCall('POST', '/api/revoke', { id })
  if (res.ok) {
    console.log(`\n  ✓ Unpaired  “${json.label ?? 'browser'}”  ${json.fingerprint ?? ''}`)
    console.log('    If that browser is open, it drops to the pairing screen; otherwise it will on next open.\n')
    process.exit(0)
  }
  const msg = json.error === 'AMBIGUOUS'
    ? 'That fingerprint prefix matches more than one browser — use more characters or the list number.'
    : json.error === 'NOT_FOUND' ? 'No paired client matches that id.  Run: harness pairings'
    : `Unpair failed (${json.error ?? res.status}).`
  console.error(`\n  ✗ ${msg}\n`)
  process.exit(1)
}

/** Read one line from stdin (used by `--stdin` password input — scripts/GUIs pipe the password in
 *  directly instead of going through the interactive masked prompt below). Resolves '' on EOF with no
 *  line, so callers must treat an empty result as "no password provided". */
function readStdinLine(): Promise<string> {
  return new Promise((resolve) => {
    const rl = createInterface({ input: process.stdin })
    let settled = false
    // Order matters: rl.close() fires the 'close' listener SYNCHRONOUSLY (re-entrantly, from inside
    // this same call), so `settled` must flip to true before calling it — otherwise the 'close'
    // handler's resolve('') would run (and win, since a Promise only honors the first resolve() call)
    // before we ever reach our own resolve(line) on the next line.
    rl.once('line', (line) => { settled = true; rl.close(); resolve(line) })
    rl.once('close', () => { if (!settled) resolve('') })
  })
}

/** Prompt on stdin with masked input (echoes `*` per keystroke), for a remote password. Reads
 *  keypress-by-keypress via the PUBLIC `readline.emitKeypressEvents` + `stdin.setRawMode` APIs rather
 *  than driving a `readline.Interface` and fighting its own internal line-redraw logic through a
 *  private `_writeToOutput` hook: with both stdio streams as TTYs, `readline.Interface` runs in
 *  `terminal: true` mode, so every keystroke (and `question()`'s own setup) re-triggers an internal
 *  `_refreshLine()` redraw that clears and rewrites the current line through that same hook — which,
 *  if muted to suppress echo, wipes out a manually-written prompt before the user ever sees it and
 *  leaves nothing on screen at all. Owning the raw keystrokes here means nothing else is redrawing the
 *  line. Falls back to a plain (unmasked) single-line read when stdin isn't a TTY — there's no
 *  terminal to suppress echo on regardless; `--stdin` is the supported path for scripted/GUI callers,
 *  this only guards a caller that piped input without passing it. */
function promptPassword(prompt: string): Promise<string> {
  if (!process.stdin.isTTY) {
    process.stdout.write(prompt)
    return readStdinLine().then((line) => { process.stdout.write('\n'); return line })
  }
  return new Promise((resolve) => {
    process.stdout.write(prompt)
    const stdin = process.stdin
    emitKeypressEvents(stdin)
    stdin.setRawMode(true)
    stdin.resume()
    let value = ''
    const cleanup = (): void => {
      stdin.removeListener('keypress', onKeypress)
      stdin.setRawMode(false)
      stdin.pause()
    }
    const onKeypress = (str: string | undefined, key: { name?: string; ctrl?: boolean; meta?: boolean }): void => {
      if (key.ctrl && (key.name === 'c' || key.name === 'd')) { cleanup(); process.stdout.write('\n'); process.exit(130) }
      if (key.name === 'return' || key.name === 'enter') { cleanup(); process.stdout.write('\n'); resolve(value); return }
      if (key.name === 'backspace') {
        if (value.length) { value = value.slice(0, -1); process.stdout.write('\b \b') }
        return
      }
      // Anything else that isn't a single printable character — arrows, tab, escape, function keys,
      // other ctrl/meta combos — is ignored outright rather than risking its raw bytes landing in the
      // password buffer.
      if (str && !key.ctrl && !key.meta && str.length === 1 && str.charCodeAt(0) >= 0x20) {
        value += str
        process.stdout.write('*')
      }
    }
    stdin.on('keypress', onKeypress)
  })
}

/** `harness remote-password set` — set/rotate this machine's persistent "remote password": the
 *  shared secret `harness link connect <machineId>` on another machine proves knowledge of, to link
 *  to this one. Not single-use and does not expire — stays valid until explicitly changed/cleared.
 *  Prefers the running daemon (so an in-progress `link connect` from elsewhere sees it immediately);
 *  falls back to writing the disk-backed store directly when no daemon is running. `--stdin` reads
 *  one line with no confirmation (for scripts/GUIs); interactively it prompts twice (masked) and requires the two to match. */
async function remotePasswordSetCommand(json: boolean, stdin: boolean): Promise<void> {
  const session = readAuthSession()
  if (!session?.machineId) {
    if (json) console.log(JSON.stringify({ ok: false, error: 'NOT_SIGNED_IN' }))
    else console.error('\n  ✗ This computer is not signed in. Account service unavailable.\n')
    process.exit(1)
    return
  }
  let password: string
  if (stdin) {
    password = (await readStdinLine()).trim()
    if (!password) {
      if (json) console.log(JSON.stringify({ ok: false, error: 'EMPTY_PASSWORD' }))
      else console.error('\n  ✗ No password read from stdin.\n')
      process.exit(1)
      return
    }
  } else {
    console.log(`\n  Set this machine's remote password. Another machine will use it to link here via`)
    console.log(`  \`harness link connect ${session.machineId}\` — nothing needs approving on this side.\n`)
    const a = await promptPassword('  New remote password: ')
    const b = await promptPassword('  Confirm remote password: ')
    if (!a || a !== b) {
      if (json) console.log(JSON.stringify({ ok: false, error: 'MISMATCH' }))
      else console.error('\n  ✗ Passwords did not match (or were empty). Nothing changed.\n')
      process.exit(1)
      return
    }
    password = a
  }
  let result: { fingerprint: string } | null = null
  try {
    const res = await daemonRequest('POST', '/api/remote-password/set', { password })
    if (res.ok) {
      const body = (await res.json().catch(() => null)) as { fingerprint?: unknown } | null
      if (typeof body?.fingerprint === 'string') result = { fingerprint: body.fingerprint }
    }
  } catch { /* fall back to the disk-backed store below */ }
  if (!result) {
    const store = new E2eeStore()
    store.init()
    result = await store.setRemotePassword(session.machineId, password)
  }
  if (json) { console.log(JSON.stringify({ ok: true, fingerprint: result.fingerprint })); process.exit(0) }
  console.log(`\n  ✓ Remote password set for this machine (${session.machineId}).`)
  console.log(`    fingerprint  ${result.fingerprint}   — verify it matches on the joining machine after \`harness link connect\`\n`)
  console.log(`  ▸ Run this on the OTHER machine:  harness link connect ${session.machineId}`)
  console.log('  ⚠ Anyone with this password can link a machine to this one. Keep it private.\n')
  if (!await settledPid()) console.log('  Start the adapter with `harness start` if joins are being rejected.\n')
  process.exit(0)
}

/** `harness remote-password clear` — remove the persistent remote password. Until a new one is set,
 *  `harness link connect` against this machine always fails with NO_REMOTE_PASSWORD. */
async function remotePasswordClearCommand(json: boolean): Promise<void> {
  let cleared = false
  let kept: string | null = null
  try {
    const res = await daemonRequest('POST', '/api/remote-password/clear')
    if (res.ok) cleared = true
    else {
      const body = (await res.json().catch(() => null)) as { error?: unknown } | null
      if (typeof body?.error === 'string' && body.error.startsWith(`${REMOTE_PASSWORD_NOT_DELETED} (`)) kept = body.error
    }
  } catch { /* fall back to the disk-backed store below */ }
  // Not after a daemon that could not delete it: it still holds the password in memory, and a delete here would only
  // hide it until its next start.
  if (!cleared && !kept) {
    const store = new E2eeStore()
    store.init()
    kept = keptSecret(() => store.clearRemotePassword())
  }
  if (kept) {
    if (json) console.log(JSON.stringify({ ok: false, error: kept }))
    else console.error(`\n  ✗ The remote password is still on this computer (${kept}). Run \`harness remote-password clear\` again.\n`)
    process.exit(1)
  }
  if (json) { console.log(JSON.stringify({ ok: true })); process.exit(0) }
  console.log('\n  ✓ Remote password cleared. This machine can no longer be linked by password until a new one is set.')
  console.log('  ▸ Run `harness remote-password set` to set a new one.\n')
  process.exit(0)
}

/** `harness remote-password status` — whether a remote password is set, and its fingerprint. */
async function remotePasswordStatusCommand(json: boolean): Promise<void> {
  let status: { hasPassword: boolean; fingerprint: string | null; setAt: number | null } | null = null
  try {
    const res = await daemonRequest('GET', '/api/remote-password/status')
    if (res.ok) {
      const body = (await res.json().catch(() => null)) as { hasPassword?: unknown; fingerprint?: unknown; setAt?: unknown } | null
      if (typeof body?.hasPassword === 'boolean') {
        status = {
          hasPassword: body.hasPassword,
          fingerprint: typeof body.fingerprint === 'string' ? body.fingerprint : null,
          setAt: typeof body.setAt === 'number' ? body.setAt : null,
        }
      }
    }
  } catch { /* fall back to the disk-backed store below */ }
  if (!status) {
    const store = new E2eeStore()
    store.init()
    status = { hasPassword: store.hasRemotePassword(), fingerprint: store.remotePasswordFingerprint(), setAt: store.remotePasswordSetAt() }
  }
  if (json) { console.log(JSON.stringify(status)); process.exit(0) }
  if (!status.hasPassword) {
    console.log('\n  No remote password set.')
    console.log('  ▸ Run `harness remote-password set` to allow another machine to link to this one.\n')
    process.exit(0)
  }
  console.log('\n  Remote password is set.')
  console.log(`    fingerprint  ${status.fingerprint}\n`)
  process.exit(0)
}

/** `harness link connect <machineId>` — join another machine using ITS persistent remote password
 *  (`harness remote-password set` on that machine), proving knowledge of the password rather than
 *  possession of a signed token. Needs only this computer's own SSO session and network — no running
 *  daemon required, same as the old `link import`. On success this machine can relay through to that
 *  machine's data plane with the CLI (not the app) terminating E2EE — see lib/remoteRelay.ts. Fully
 *  automatic on success: no approval step runs on the target machine beyond having set the password. */
/** Turn a `connectWithPassword` failure code into a full instructive sentence — mirrors `pairCommand`'s
 *  `messages` map above, extended to handle the two codes that carry extra data (`RATE_LIMITED`'s
 *  `retryAt`, `CONNECTION_CLOSED:<code>`'s embedded close code). Every branch, including the fallback,
 *  sentence-wraps the code — a bare code must never reach the terminal. */
/** `machine` is how the caller refers to the target — its display name when the caller knows one
 *  (`--name=`), else the raw id, which is all a terminal user has. */
function humanizeLinkError(error: string, machine: string, retryAt?: number): string {
  if (error === 'RATE_LIMITED') {
    if (typeof retryAt === 'number') {
      const minutes = Math.ceil((retryAt - Date.now()) / 60_000)
      return minutes > 0
        ? `Too many wrong attempts on ${machine}. Try again in ${minutes} minute${minutes === 1 ? '' : 's'}.`
        : `Too many wrong attempts on ${machine}. Try again now.`
    }
    return `Too many wrong attempts on ${machine}. Wait a few minutes and try again.`
  }
  if (error.startsWith('CONNECTION_CLOSED:')) {
    return `The connection closed unexpectedly (code ${error.slice('CONNECTION_CLOSED:'.length)}) before linking finished. Try again.`
  }
  const messages: Record<string, string> = {
    NO_REMOTE_PASSWORD: `Machine ${machine} has no remote password set. Ask its operator to run \`harness remote-password set\` there first.`,
    BAD_INTENT: 'The connection request was malformed — this usually means a version mismatch. Update harness on both machines and try again.',
    WRONG_PASSWORD: 'That password is wrong. Check it against the other machine and try again.',
    BUSY: `Machine ${machine} is already handling another link attempt. Wait a moment and try again.`,
    TIMEOUT: `Machine ${machine} didn't respond in time. Make sure it's running \`harness start\` and reachable, then try again.`,
    SEND_FAILED: 'Could not reach the relay to start linking. Check your network connection and try again.',
    DERIVE_FAILED: 'Could not process the password locally. Try again; if it persists, restart harness and retry.',
    SELECT_FAILED: `Could not find machine ${machine}, or it isn't reachable right now. Check the id and that it has run \`harness start\`.`,
    PAIR_FAILED: `Linking failed on ${machine}'s side. Try again; if it persists, check its status there with \`harness status\`.`,
    PROTOCOL_ERROR: 'Something unexpected happened during the handshake. Try again; if it persists, update harness on both machines.',
    CONNECTION_ERROR: 'Could not reach the relay. Check your network connection and try again.',
  }
  return messages[error] ?? `Linking failed (${error}). Try again; if it persists, check both machines are on the latest harness version.`
}

async function linkConnectCommand(machineId: string | undefined, stdin: boolean, json: boolean, displayName?: string): Promise<void> {
  if (!machineId) {
    if (json) console.log(JSON.stringify({ ok: false, error: 'MISSING_MACHINE_ID' }))
    else console.error('Usage: harness link connect <machineId>   (the remote password is set on that machine via harness remote-password set)')
    process.exit(1)
    return
  }
  const session = readAuthSession()
  if (!session) {
    if (json) console.log(JSON.stringify({ ok: false, error: 'NOT_SIGNED_IN' }))
    else console.error('\n  ✗ Not signed in. Account service unavailable.\n')
    process.exit(1)
    return
  }
  let password: string
  if (stdin) {
    password = (await readStdinLine()).trim()
    if (!password) {
      if (json) console.log(JSON.stringify({ ok: false, error: 'EMPTY_PASSWORD' }))
      else console.error('\n  ✗ No password read from stdin.\n')
      process.exit(1)
      return
    }
  } else {
    console.log(`\n  Linking to machine ${machineId}.`)
    console.log('  Enter the remote password set on THAT machine (`harness remote-password set`) —')
    console.log('  this proves you know it; nothing needs approving there.\n')
    password = await promptPassword(`  Remote password for ${machineId}: `)
  }
  const result = await linkMachineWithPassword(machineId, password, displayName, json ? (stage) => console.log(JSON.stringify({ stage })) : undefined)
  if (!result.ok) {
    if (json) {
      console.log(JSON.stringify({ ok: false, error: result.error, message: result.message, ...(result.retryAt !== undefined ? { retryAt: result.retryAt } : {}) }))
    } else {
      console.error(`\n  ✗ ${result.message}\n`)
    }
    process.exit(1)
    return
  }
  if (json) { console.log(JSON.stringify({ ok: true, fingerprint: result.fingerprint, machineId, mutual: result.mutual })); process.exit(0) }
  console.log(`\n  ✓ Linked machine ${machineId}${result.mutual ? ' — both ways' : ''}`)
  console.log(`    fingerprint  ${result.fingerprint}   — verify it matches \`harness remote-password status\`'s output on the other machine`)
  if (!result.mutual) console.log(`    ${machineId} runs an older harness: it can't reach this machine back until it is updated and linked again.`)
  console.log('')
  process.exit(0)
}

/**
 * The link itself, as `harness link connect` and `harness remote` both do it: this computer's SSO
 * token and identity, the remote password proved against THAT machine, and its peer pinned here.
 * This machine says who it is inside the handshake, so a target that understands it pins it back;
 * when it did (`mutual`), that machine is trusted here as a client too — one link, both directions.
 */
async function linkMachineWithPassword(
  machineId: string,
  password: string,
  displayName?: string,
  onProgress?: (stage: PwConnectProgress) => void,
): Promise<{ ok: true; fingerprint: string; mutual: boolean } | { ok: false; error: string; message: string; retryAt?: number }> {
  const session = readAuthSession()
  if (!session) return { ok: false, error: 'NOT_SIGNED_IN', message: 'Not signed in. Account service unavailable.' }
  const auth = new AuthSessionManager(backendHttpBase())
  let accessToken: string
  try {
    accessToken = await auth.accessToken()
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err)
    return { ok: false, error: 'AUTH_FAILED', message: `Could not refresh this computer's SSO session (${detail}). Account service unavailable.` }
  }
  const store = new E2eeStore()
  store.init()
  const result = await connectWithPassword({
    targetMachineId: machineId,
    password,
    selfIdentity: store.getIdentity(),
    accessToken,
    backendWsBase: env.BACKEND_WS_URL.replace(/\/$/, ''),
    autonomousEnv: session.autonomousEnv,
    onProgress,
    self: { kind: 'machine', label: hostname(), ...(session.machineId ? { machineId: session.machineId } : {}) },
  })
  if (!result.ok) return { ok: false, error: result.error, message: humanizeLinkError(result.error, displayName || machineId, result.retryAt), retryAt: result.retryAt }
  const label = displayName || machineId
  new MachinePeerStore().pin(machineId, b64e(result.peerPub), label, Date.now())
  const mutual = result.mutual && !!session.machineId
  if (mutual) await trustLinkedMachine({ pub: b64e(result.peerPub), machineId, kind: 'machine', label })
  return { ok: true, fingerprint: result.fingerprint, mutual }
}

/** Trust a just-linked machine as a client of THIS one. The running daemon holds paired.json in memory
 *  (and rewrites it whole), so the write has to go through it; with no daemon, the file is written directly. */
async function trustLinkedMachine(peer: LinkedPeer): Promise<void> {
  try {
    const res = await daemonRequest('POST', '/api/link/trust-peer', peer)
    if (res.ok) return
  } catch { /* fall back to the disk-backed store below */ }
  const store = new E2eeStore()
  store.init()
  if (!store.isPaired(peer.pub)) store.addPaired(peer.pub, peer.label, Date.now(), 'web', { machineId: peer.machineId, kind: peer.kind })
  // The daemon seeds the group from this pin and pairing when it next starts, and syncs from there.
}


/** `harness link list` — machines this one has linked (CLI-to-CLI/machine-node trust, not browsers). */
async function linkListCommand(): Promise<void> {
  const peers = new MachinePeerStore().list()
  if (!peers.length) {
    console.log('\n  No machines linked yet.')
    console.log('  ▸ Run `harness remote-password set` on the other machine, then `harness link connect <machineId>` here.\n')
    process.exit(0)
  }
  console.log('\n  Linked machines:\n')
  peers.forEach((p, i) => {
    const when = new Date(p.linkedAt).toISOString().slice(0, 16).replace('T', ' ')
    console.log(`   ${String(i + 1).padStart(2)}. ${p.machineId}  ${p.fingerprint}  (linked ${when})`)
  })
  process.exit(0)
}

/** `harness link unlink <machineId>` — remove a linked machine's trust pin. */
async function linkUnlinkCommand(machineId: string | undefined): Promise<void> {
  if (!machineId) { console.error('Usage: harness link unlink <machineId>   (see: harness link list)'); process.exit(1) }
  // Through the daemon: the machine leaves the trust group, so every other member drops it too.
  const viaGroup = await daemonGroupRemove(machineId as string)
  const removed = new MachinePeerStore().unlink(machineId as string) || viaGroup
  if (!removed) {
    console.error(`\n  ✗ No linked machine matches "${machineId}".`)
    console.error('  ▸ Run `harness link list` to see what\'s linked.\n')
    process.exit(1)
    return
  }
  console.log(`\n  ✓ Unlinked ${machineId}${viaGroup ? ' — and removed from your trust group' : ''}\n`)
  process.exit(0)
}

/** Ask the running daemon to remove a trust-group member; false when there is no daemon or no match. */
async function daemonGroupRemove(selector: string): Promise<boolean> {
  try {
    const res = await daemonRequest('POST', '/api/group/remove', { selector })
    return res.ok
  } catch {
    return false
  }
}

/** `harness group list|sync|remove` — every machine and phone that trusts every other through links. */
async function groupCommand(sub: string | undefined, arg: string | undefined, json: boolean): Promise<void> {
  if (!sub || sub === 'list') {
    const members = new TrustGroupStore().list()
    if (json) { console.log(JSON.stringify({ members })); process.exit(0) }
    if (!members.length) {
      console.log('\n  No trust group yet. Link another machine (`harness link connect <machineId>`) or a phone to start one.\n')
      process.exit(0)
    }
    console.log('\n  Trust group — each of these reaches every other:\n')
    members.forEach((m, i) => {
      const id = m.kind === 'machine' ? m.machineId : 'viewer app'
      console.log(`   ${String(i + 1).padStart(2)}. ${m.label}  ${id}  ${m.fingerprint}`)
    })
    console.log('')
    process.exit(0)
  }
  if (sub === 'sync') {
    try {
      const res = await daemonRequest('POST', '/api/group/sync')
      if (!res.ok) throw new Error(String(res.status))
    } catch (error) {
      console.error(`\n  ✗ ${error instanceof PipeUnproven ? error.message : daemonUnreachableText((error as { cause?: unknown }).cause ?? error)}\n`)
      process.exit(1)
    }
    console.log('\n  ✓ Comparing with every reachable member now.\n')
    process.exit(0)
  }
  if (sub === 'remove') {
    if (!arg) { console.error('Usage: harness group remove <machineId|#|fingerprint>   (see: harness group list)'); process.exit(1) }
    if (!(await daemonGroupRemove(arg as string))) {
      console.error(`\n  ✗ Could not remove "${arg}" — no member matches, or harness is not running here (harness start).\n`)
      process.exit(1)
    }
    console.log(`\n  ✓ Removed ${arg} from the trust group. Every member drops it as they sync.\n`)
    process.exit(0)
  }
  console.error(`Unknown command: group ${sub}`)
  process.exit(1)
}

/** `harness devices list|show|remove|history|dismiss|rebaseline` — the account's device key log, as this machine verified it. */
async function devicesCommand(sub: string | undefined, arg: string | undefined, flags: string[]): Promise<void> {
  const json = flags.includes('--json')
  const call = async (method: 'GET' | 'POST', path: string, body?: unknown): Promise<{ status: number; json: Record<string, unknown> }> => {
    try {
      const { res, json: out } = await daemonCall(method, path, body)
      return { status: res.status, json: out }
    } catch (error) {
      console.error(`\n  ✗ ${daemonUnreachableText((error as { cause?: unknown }).cause ?? error)}\n`)
      process.exit(1)
    }
  }
  /** A route an older running daemon does not have answers 404: it needs restarting onto this version. */
  const needsNewerDaemon = (status: number): void => {
    if (status !== 404) return
    console.error('\n  ✗ This needs a newer Harness running here. Restart it: harness stop && harness start\n')
    process.exit(1)
  }
  type Row = { pub: string; label: string; kind: string; machineId: string; addedAt: number; fingerprint: string; self: boolean; seq?: number; firstSeen?: number; pending?: boolean; suspended?: boolean }
  const listing = async (): Promise<{
    members: Row[]; frozen: { reason: string } | null; frozenPeers: string[]; lastSeen?: Record<string, number>
    pending?: string[]; suspended?: string[]; conflict?: { pub: string; label: string; fingerprint: string; addedAt: number; afterJoin: boolean } | null
    departed?: Array<{ pub: string; label: string; fingerprint: string; removedBy: string; removedByLabel: string; selfRemoved: boolean }>
  }> => {
    const { status, json: out } = await call('GET', '/api/devices')
    if (status !== 200) { console.error('\n  ✗ The device list is not available (is this machine signed in?).\n'); process.exit(1) }
    return out as never
  }
  if (!sub || sub === 'list') {
    const out = await listing()
    if (json) { console.log(JSON.stringify(out)); process.exit(0) }
    if (out.frozen) console.log(`\n  ⚠ FROZEN (${out.frozen.reason}): the backend served a device list that does not match what this machine verified. No device is added until you review it: harness devices rebaseline`)
    if (out.frozenPeers.length) console.log(`\n  ⚠ Frozen on: ${out.frozenPeers.join(', ')}`)
    // This machine's own code is shown even before the log holds it, from the key on disk (read-only).
    const pub = peekIdentityPub()
    const selfFp = pub ? thisDeviceFingerprint(false) : null
    for (const line of formatDeviceList(out, Date.now(), selfFp ? { label: thisDeviceLabel(), fp: selfFp } : undefined)) console.log(line)
    process.exit(0)
  }
  /** A key code or selector as matched: upper case, spaces and separators dropped. */
  const norm = (v: string): string => v.toUpperCase().replace(/[·\s-]/g, '')
  // A device by its number in the list (its place in the log, which `list` prints on each row and
  // which only shifts when a device is removed) or by the start of its fingerprint; `show` and
  // `remove` resolve it the same way. The number is NOT the display position: that moves with activity.
  //
  // An all-digit argument is a list number, never a key-code prefix, unless it has 4 or more digits and
  // names no device in the list: then it is the start of a key code ("1111·2222" typed as 1111). A short
  // number out of range is an error rather than a prefix match, because `remove` cannot be undone and
  // `remove 4` must not take out whichever device's key code happens to start with 4.
  // Decided on the selector as matched (spaces and separators dropped), so " 1" is #1 and not the
  // key code starting with 1. `key` is what `remove` echoes when it is a number.
  const resolve = (arg: string, members: Row[]): { row: Row; byNumber: boolean; key: string } => {
    const key = norm(arg)
    // Only spaces and separators: an empty prefix would match every device.
    if (key === '') { console.error('Usage: harness devices show|remove <#|fingerprint>   (see: harness devices list)'); process.exit(1) }
    const ordered = logOrder(members)
    if (/^\d+$/.test(key)) {
      const byIndex = ordered[Number(key) - 1]
      if (byIndex) return { row: byIndex, byNumber: true, key }
      if (key.length < 4) { console.error(`\n  ✗ No device #${key} (see: harness devices list)\n`); process.exit(1) }
    }
    const matches = ordered.filter((m) => norm(m.fingerprint).startsWith(key))
    if (matches.length !== 1) { console.error(`\n  ✗ ${matches.length ? 'More than one device matches' : 'No device matches'} "${arg}".\n`); process.exit(1) }
    return { row: matches[0], byNumber: false, key }
  }
  if (sub === 'show') {
    if (!arg) { console.error('Usage: harness devices show|remove <#|fingerprint>   (see: harness devices list)'); process.exit(1) }
    const { members, lastSeen } = await listing()
    const { row: target } = resolve(arg, members)
    if (json) { console.log(JSON.stringify({ ...target, lastSeen: lastSeen?.[target.pub] })); process.exit(0) }
    for (const line of formatDeviceDetail(target, lastSeen?.[target.pub], Date.now())) console.log(line)
    process.exit(0)
  }
  if (sub === 'remove') {
    if (!arg) { console.error('Usage: harness devices show|remove <#|fingerprint>   (see: harness devices list)'); process.exit(1) }
    const { members } = await listing()
    const { row: target, byNumber, key } = resolve(arg, members)
    if (target.self) { console.error('\n  ✗ That is this machine. Sign out with: harness logout\n'); process.exit(1) }
    // A number or a short (under 4) key-code start is echoed and confirmed first (see removeConfirmation);
    // a longer start of the key code needs no echo.
    const confirm = removeConfirmation({ byNumber, key }, { yes: flags.includes('--yes'), interactive: Boolean(process.stdin.isTTY && process.stdout.isTTY) })
    if (confirm === 'refuse') {
      console.error(`\n  ✗ Not removing "${arg}" without a terminal to confirm. Use the key code instead: harness devices remove ${target.fingerprint}\n`)
      process.exit(1)
    }
    if (confirm === 'ask') {
      const answer = await askLine(`\n  Remove "${target.label || '(no name)'}"  ${target.fingerprint}?  It is signed out and its key is spent. [y/N] `)
      if (!confirmsRemoval(answer)) { console.log('\n  Cancelled — nothing removed.\n'); process.exit(0) }
    }
    const { status, json: out } = await call('POST', '/api/devices/remove', { pub: target.pub })
    if (status !== 200) { console.error(`\n  ✗ Could not remove ${target.label}: ${String(out.error ?? status)}${out.detail ? ` (${String(out.detail)})` : ''}\n`); process.exit(1) }
    console.log(`\n  ✓ Removed ${target.label}. Every device stops trusting it; it is signed out.\n`)
    process.exit(0)
  }
  if (sub === 'history') {
    const { status, json: out } = await call('GET', '/api/devices/history')
    needsNewerDaemon(status)
    if (status !== 200) { console.error('\n  ✗ The device history is not available (is this machine signed in?).\n'); process.exit(1) }
    if (json) { console.log(JSON.stringify(out)); process.exit(0) }
    for (const line of formatDeviceHistory(out as never)) console.log(line)
    process.exit(0)
  }
  if (sub === 'dismiss') {
    let target: { pub: string; label: string } | null = null
    if (arg) {
      const out = await listing()
      // A key that joined and left before anyone looked is no longer in the list: named by its key code.
      const key = norm(arg)
      const gone = key.length >= 4 ? (out.departed ?? []).filter((d) => norm(d.fingerprint).startsWith(key)) : []
      const listed = out.members.some((m) => norm(m.fingerprint).startsWith(key))
      target = gone.length === 1 && !listed ? gone[0] : resolve(arg, out.members).row
    }
    // One device named is "It's mine" for it: the account's other devices are told too, and stop showing
    // it as new. Every device at once is only "seen here" — nobody vouched for each one.
    const { status, json: out } = await call('POST', '/api/devices/dismiss', target ? { pub: target.pub, confirm: true } : {})
    needsNewerDaemon(status)
    if (status !== 200) { console.error(`\n  ✗ Could not mark ${target ? 'it' : 'them'} as seen (is this machine signed in?).\n`); process.exit(1) }
    const name = target?.label || '(no name)'
    console.log(!target ? '\n  ✓ Marked every device as seen.\n'
      : out.shared === true ? `\n  ✓ Marked ${name} as yours, here and on your other devices.\n`
        : `\n  ✓ Marked ${name} as seen.\n`)
    process.exit(0)
  }
  if (sub === 'rebaseline') {
    const confirm = flags.includes('--yes')
    // Always preview first: --yes confirms with the head that was shown, so what gets trusted is what
    // was listed (a backend that swaps the list in between is refused).
    // The backend serves another account's list under this sign-in: a review does not switch accounts.
    const otherAccount = (s: number, body: unknown): boolean => s === 409 && (body as { error?: unknown } | null)?.error === 'OTHER_ACCOUNT'
    const OTHER_ACCOUNT = '\n  ✗ The device list now belongs to a different account than the one you signed in with. Account service unavailable.\n'
    const { status, json: out } = await call('POST', '/api/devices/rebaseline', { confirm: false })
    if (otherAccount(status, out)) { console.error(OTHER_ACCOUNT); process.exit(1) }
    if (status !== 200) { console.error('\n  ✗ Could not read a valid device list from the backend.\n'); process.exit(1) }
    const r = out as { head?: { seq: number; hash: string }; added: Row[]; removed: Row[] }
    if (!confirm) {
      if (json) { console.log(JSON.stringify(out)); process.exit(0) }
      console.log('\n  Trusting the backend\'s device list again would:')
      for (const m of r.added) console.log(`    + add     ${m.label || '(no name)'}  ${m.kind}`)
      for (const m of r.removed) console.log(`    − remove  ${m.label || '(no name)'}  ${m.kind}`)
      if (!r.added.length && !r.removed.length) console.log('    (change no device)')
      console.log('\n  Only if every device listed is yours: harness devices rebaseline --yes\n')
      process.exit(0)
    }
    const done = await call('POST', '/api/devices/rebaseline', { confirm: true, ...(r.head ? { head: r.head } : {}) })
    if (otherAccount(done.status, done.json)) { console.error(OTHER_ACCOUNT); process.exit(1) }
    if (done.status === 409) { console.error('\n  ✗ The device list changed while you were reviewing it. Run it again.\n'); process.exit(1) }
    if (done.status !== 200) { console.error('\n  ✗ Could not read a valid device list from the backend.\n'); process.exit(1) }
    if (json) { console.log(JSON.stringify(done.json)); process.exit(0) }
    console.log('\n  Trusting the backend\'s device list again:')
    for (const m of r.added) console.log(`    + added    ${m.label || '(no name)'}  ${m.kind}`)
    for (const m of r.removed) console.log(`    − removed  ${m.label || '(no name)'}  ${m.kind}`)
    if (!r.added.length && !r.removed.length) console.log('    (no device changed)')
    console.log('\n  ✓ Done.\n')
    process.exit(0)
  }
  console.error(`Unknown command: devices ${sub}`)
  process.exit(1)
}

/** One row of `GET /api/machines`. Only the fields this CLI shows are declared. */
interface OwnerMachineRow {
  machineId: string
  name: string | null
  hostname: string | null
  status: string
  agentCount: number
}

/** The caller's machines, newest first. The backend already excludes deleted ones. */
async function fetchMachines(headers: Record<string, string>): Promise<OwnerMachineRow[]> {
  const data = await requestJson<{ machines?: OwnerMachineRow[] }>('GET', '/api/machines', undefined, headers)
  return data.machines ?? []
}

/** A machine's own name, else the hostname of the computer that last connected it. */
function machineLabel(machine: OwnerMachineRow): string {
  return machine.name?.trim() || machine.hostname?.trim() || '(unnamed)'
}

/** The account's machines as `--machine` resolves them (`harness new`, `ps`, `show`, `wait`, `close`), and `remote` lists them. */
async function ownedMachines(): Promise<NewMachine[]> {
  const { session, headers } = await controlPlaneAuth()
  return (await fetchMachines(headers)).map((machine) => ({
    machineId: machine.machineId,
    label: machineLabel(machine),
    status: machine.status || 'unknown',
    current: machine.machineId === session.machineId,
  }))
}

/** What `--machine` resolves among (`harness new`, `ps`, `show`, `wait`, `close`): the account's machines, then the
 *  ones other accounts share with it that it may use (lib/newCommand.ts `machineChoices`). */
async function usableMachines(): Promise<NewMachine[]> {
  const { session, headers } = await controlPlaneAuth()
  const data = await requestJson<{ machines?: MachineRow[]; sharedMachines?: MachineRow[] }>('GET', '/api/machines', undefined, headers)
  return machineChoices(data, session.machineId ?? null)
}

/** True when `id` names this machine — accepts the short prefix the list prints, not just the full id. */
function matchesMachineId(machineId: string, id: string): boolean {
  return machineId === id || machineId.startsWith(id)
}

/** `harness machines` — every machine on this account, with this computer's own marked. */
async function machinesListCommand(json: boolean): Promise<void> {
  const { session, headers } = await controlPlaneAuth()
  const machines = await fetchMachines(headers)
  if (json) {
    for (const machine of machines) {
      console.log(JSON.stringify({ ...machine, current: machine.machineId === session.machineId }))
    }
    process.exit(0)
  }
  if (!machines.length) {
    console.log('\n  No machines on this account yet.\n  Run `harness start` to connect this computer as one.\n')
    process.exit(0)
  }
  const rows = machines.map((machine) => ({
    id: machine.machineId.slice(0, 8),
    name: machineLabel(machine),
    status: machine.status || 'unknown',
    agents: String(machine.agentCount ?? 0),
    current: machine.machineId === session.machineId,
  }))
  const nameWidth = Math.max(4, ...rows.map((row) => row.name.length))
  const statusWidth = Math.max(6, ...rows.map((row) => row.status.length))
  console.log('')
  console.log(`  ${'MACHINE'.padEnd(8)}  ${'NAME'.padEnd(nameWidth)}  ${'STATUS'.padEnd(statusWidth)}  AGENTS`)
  for (const row of rows) {
    const line = `  ${row.id.padEnd(8)}  ${row.name.padEnd(nameWidth)}  ${row.status.padEnd(statusWidth)}  ${row.agents.padStart(6)}`
    console.log(row.current ? `${line}   ← this computer` : line)
  }
  console.log('\n  Delete one:  harness machines delete <machine>\n')
  process.exit(0)
}

/**
 * `harness machines delete <machine>` — remove ANOTHER of your machines from this account.
 *
 * Deleting the machine this CLI is running as is refused, and refused BEFORE any network call. That
 * delete revokes the very credential the command is authenticating with: the daemon would be told to
 * wipe its session and stop while the command that asked for it is still running, and the operation
 * the user actually wants there has its own name — `harness logout` detaches this computer and stops
 * the daemon cleanly. The web UI can still delete this machine; that path is the one the daemon's
 * revoke handling exists for.
 */
async function machinesDeleteCommand(id: string | undefined, assumeYes: boolean): Promise<void> {
  if (!id) {
    console.error('Usage: harness machines delete <machine>   (see: harness machines)')
    process.exit(1)
    return
  }
  // Read the session straight off disk for this first check: refusing THIS machine must not depend on
  // a token refresh, which is a network round trip that can fail or hang. The refusal is a local fact.
  const local = readAuthSession()
  const refuseSelf = (): never => {
    console.error('\n  ✗ That is THIS computer\'s machine — refusing to delete it from here.')
    console.error('  ▸ To sign this computer out:      harness logout')
    console.error('  ▸ To also clear its local state:  harness reset\n')
    process.exit(1)
  }
  if (local?.machineId && matchesMachineId(local.machineId, id)) refuseSelf()

  const { session, headers } = await controlPlaneAuth()
  const machines = await fetchMachines(headers)
  const matches = machines.filter((machine) => matchesMachineId(machine.machineId, id))
  if (!matches.length) {
    console.error(`\n  ✗ No machine matches "${id}".`)
    console.error('  ▸ Run `harness machines` to see them.\n')
    process.exit(1)
    return
  }
  if (matches.length > 1) {
    console.error(`\n  ✗ "${id}" matches ${matches.length} machines:\n`)
    for (const machine of matches) console.error(`     ${machine.machineId.slice(0, 8)}  ${machineLabel(machine)}`)
    console.error('\n  ▸ Use more characters of the id.\n')
    process.exit(1)
    return
  }
  const target = matches[0]
  // Re-checked against the RESOLVED id: a short prefix that missed the session's machineId above can
  // still resolve to this computer's machine here.
  if (session.machineId === target.machineId) refuseSelf()

  if (!assumeYes) {
    process.stdout.write(
      `\n  Delete machine ${target.machineId.slice(0, 8)} (${machineLabel(target)})?`
      + ' Its agents stop being reachable and the computer running it signs out.'
      + '\n  Type the short id to confirm: ',
    )
    const answer = (await readStdinLine()).trim()
    if (answer !== target.machineId.slice(0, 8)) {
      console.log('\n  Cancelled — nothing was deleted.\n')
      process.exit(1)
    }
  }
  await requestJson('DELETE', `/api/machines/${target.machineId}`, undefined, headers)
  console.log(`\n  ✓ Deleted ${target.machineId.slice(0, 8)} (${machineLabel(target)}).`)
  console.log('    If that computer is running the daemon it signs out and stops on its own.\n')
  process.exit(0)
}

/** `harness status` — print the info block with the current running state. */
async function status(): Promise<void> {
  const pid = await settledPid()
  const alive = pid != null && isAlive(pid)
  const session = readAuthSession()
  const daemonStatus = alive ? await runningDaemonStatus() : null
  const signedIn = daemonStatus?.signedIn ?? session !== null
  if (!alive) {
    registry.load()
    try { await registry.flush() }
    catch (error) { console.error(`[registry] status flush failed · ${errorKind(error)}`) }
  }
  // A daemon whose start-up failed is alive and answering, but nothing on this machine works. Say so
  // in the one line a person reads, rather than leaving it looking like an ordinary slow start.
  const safeMode = alive ? readSafeModeMarker(env.ADAPTER_DATA_DIR, isAlive) : null
  // A core that cannot answer — restarting, starting, crash-looping — is described by its master.
  const masterStatus = alive ? readStatusFile(HARNESSD_STATUS_FILE, pid) : null
  const master = daemonStatus == null ? describeMasterStatus(masterStatus) : null
  printInfoBlock({
    // The backend link is the daemon's own business, so `status` is where it is read — `start` no
    // longer waits to see it, and a daemon with no backend is still serving every local agent.
    // Signed out is a WAY OF RUNNING, not a reason to say nothing: the daemon serves this computer,
    // and `machine: not signed in` in place of the whole block hid a running daemon and its agents.
    // In a sandbox (an agent's, in Codex) the liveness check itself is refused: say what is known.
    status: !alive
      ? (sandboxed({ pid }) ? '◌ out of reach · a sandbox keeps this shell from Harness; run harness status outside it' : '○ stopped')
      : master
        ? master
      : safeMode
        ? `◍ safe mode · start-up failed on v${safeMode.version} — waiting for a fixed build (${safeMode.error.split('\n')[0]})`
      : !signedIn
        ? '● running · this computer only (not signed in)'
        : daemonStatus == null
          ? '● running · not answering yet'
          : daemonStatus.connected
            ? '● running · backend connected'
            : '● running · backend offline — retrying in the background',
    pid: pid ?? 0,
    supervisor: masterStatus?.platform && supervisorRow(masterStatus.platform),
    machineId: session?.machineId,
    sessions: daemonStatus?.sessions ?? 0,
    // A stopped daemon answers nothing, so this falls back to the local build — which is what will run.
    version: daemonStatus?.version ?? VERSION,
    node: daemonStatus?.node,
    // Read from disk, not the daemon: it answers the same with the daemon stopped.
    // Signed out, devlog.json is the last account's copy: claiming membership from it would be wrong.
    // It is left on disk at logout on purpose: clearing it would drop the freeze and the rollback
    // protection with it. The stale window is after signing in again, possibly to a different account:
    // devlog.json still holds the previous account's log until the devlog syncer replaces it, so
    // `status` can say "(in your account)" from it for a while; that window is accepted.
    // A retired key with none in its place still says something, though: being removed from the
    // account is itself what signs a machine out (the daemon clears the session as it spends the key).
    // A log that cannot be read leaves the row out: the line below names the file.
    device: (() => {
      let devlog: ReturnType<DeviceLogStore['read']>
      try { devlog = new DeviceLogStore().read() } catch (error) {
        if (error instanceof StateFileUnreadable) return undefined
        throw error
      }
      return deviceStatusValue(
        thisDeviceFingerprint(false),
        session
          ? deviceRegistration(peekIdentityPub(), devlog, identitySpent())
          : !peekIdentityPub() && identitySpent() ? 'removed' : null,
        devlog.conflict?.fingerprint,
      ) ?? undefined
    })(),
    // A status command can run with different shell settings from the daemon. Report the daemon's
    // connection, not those of this short-lived caller; missing fields on older daemons stay unknown.
    connection: {
      backendUrl: alive ? daemonStatus?.backendUrl ?? null : env.BACKEND_WS_URL,
      autonomousEnv: alive ? daemonStatus?.autonomousEnv ?? null : session?.autonomousEnv ?? env.AUTONOMOUS_ENV,
      signedIn,
      dataDir: alive ? daemonStatus?.dataDir ?? null : env.ADAPTER_DATA_DIR,
      authDir: alive ? daemonStatus?.authDir ?? null : AUTH_DIR,
    },
  })
  // Only Linux moves ~/.harness; a move that is held or failed says what to do.
  const moveLine = process.platform === 'linux' ? moveStatusLine(readMoveRecord(accountHome(), process.env)) : null
  if (moveLine) console.log(`  ${moveLine}\n`)
  const unreadable = unreadableTrustLines()
  if (unreadable.length) console.log(`${unreadable.join('\n')}\n`)
  process.exit(0)
}

import { orchestratorCommand } from './orchestrator/command.js'
import { paneOwner, sendCommand, sendPane } from './messages/command.js'
import { keysCommand } from './messages/keysCommand.js'
import { ensureCommand } from './agentClient/ensure.js'
import { ensureDaemonForProgram } from './lib/programDaemon.js'
import { agentOrigin, closeCommand, deleteCommand, goalCommand, psCommand, replyCommand, resumeCommand, routeCommand, showCommand, tellCommand, waitCommand, watchCommand, whoamiCommand } from './agentClient/commands.js'
import { agentsHelp, helpFor } from './agentClient/help.js'
import { openUrlCommand } from './agentClient/openUrl.js'
import { harnessRunner, mcpCommand } from './agentClient/mcp.js'
import { settingsCommand } from './agentClient/settings.js'
import { mcpServersCommand } from './agentClient/mcpServers.js'
import { computerUseCommand } from './agentClient/computerUse.js'
import { browserCommand } from './agentClient/browser.js'
import { accountHome } from './lib/accountHome.js'

// ── arg parse ──────────────────────────────────────────────────────────────────────────────────
// `hn` is the terminal client's short name (like tmux, fzf): the same CLI, entered at `tui`. A call
// back into this CLI from `hn` (login, start) is marked and runs as plain `harness`.
if (/^hn(\.js)?$/.test(process.argv[1]?.split(/[\\/]/).pop() ?? '') && process.env.HARNESS_SELF !== '1') process.argv.splice(2, 0, 'tui')
const [, , cmd, ...rest] = process.argv
const flags = rest.filter((a) => a.startsWith('-'))
const args = rest.filter((a) => !a.startsWith('-'))
const foreground = flags.includes('--foreground') || flags.includes('-f')
const repair = flags.includes('--repair')

/** `argv` with the first occurrence of `token` removed, order otherwise untouched — how a subcommand
 *  word is dropped from an argv that is otherwise passed straight to a child. Flags typed BEFORE the
 *  word survive, which a slice from its index would discard. */
function withoutFirst(argv: string[], token: string): string[] {
  const at = argv.indexOf(token)
  return at < 0 ? argv : [...argv.slice(0, at), ...argv.slice(at + 1)]
}

if (cmd === 'help' && args[0] === 'agents') { console.log(agentsHelp()); process.exit(0) }
if (!cmd || cmd === '--help' || cmd === '-h' || cmd === 'help') usage()
// `--json` adds the terminal host protocol this build needs: the updater's canary reads it (lib/selfUpdate.ts
// `runCanary`) to hold a build back until a host of that protocol is installed. A build from before prints its
// version alone either way, which the canary reads as protocol 2.
if (cmd === 'version' || cmd === '--version' || cmd === '-v') {
  console.log(flags.includes('--json') ? JSON.stringify({ version: VERSION, ptyProtocol: PTY_PROTOCOL }) : VERSION)
  process.exit(0)
}
// On Windows a command reads the process table through the terminal host this account installed, never one its
// environment names; harnessd's own processes read their host's (lib/windows/commandProcessTable.ts).
commandProcessTable(cmd)

switch (cmd) {

  case 'send':
    sendCommand(rest).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'keys':
    keysCommand(rest).then(code => { process.exitCode = code }).catch(onError)
    break
  // A pane's BROWSER script asking whether a phone takes the page (agentClient/openUrl.ts). Not for people.
  case 'open-url':
    openUrlCommand(rest).then(code => { process.exitCode = code }).catch(() => { process.exitCode = 1 })
    break
  case 'whoami':
    whoamiCommand(rest, { machines: ownedMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'ps':
    psCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'settings':
    settingsCommand(rest, { port: daemonPort() }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'mcp-servers': {
    // Refused in a pane a Harness daemon made, as `harness mcp` tells one (#1881's P3): an engine there may set none of
    // the variables `outsideCaller` reads. A pty host pane (Windows) is always Harness's.
    const pane = sendPane(process.env)
    process.exitCode = mcpServersCommand(rest, { inPane: !!pane && (!pane.startsWith('%') || !!paneOwner(pane)) })
    break
  }
  case 'computer-use': {
    // Machine MCP servers too, refused in a Harness pane alike.
    const pane = sendPane(process.env)
    process.exitCode = computerUseCommand(rest, { inPane: !!pane && (!pane.startsWith('%') || !!paneOwner(pane)) })
    break
  }
  case 'browser':
    // An agent drives the browser its person started for it (agentClient/browser.ts).
    browserCommand(rest).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'mcp': {
    const pane = sendPane(process.env)
    mcpCommand({ run: harnessRunner(SCRIPT_PATH), inPane: !!pane && (!pane.startsWith('%') || !!paneOwner(pane)) }).then(code => { process.exitCode = code }).catch(onError)
    break
  }
  case 'show':
    showCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'reply':
    replyCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'route':
    routeCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'resume':
    resumeCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'tell':
    tellCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'wait':
    waitCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'watch':
    watchCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'close':
    closeCommand(rest, { machines: usableMachines }).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'delete':
    deleteCommand(rest).then(code => { process.exitCode = code }).catch(onError)
    break
  // Hachi's goals (services/goals.ts): the daemon answers Hachi alone, so this needs no machine list.
  case 'goal':
    goalCommand(rest).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'orchestrator':
    orchestratorCommand(rest).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'start': {
    // Reading the options never starts, stops or touches anything.
    if (flags.includes('--help') || flags.includes('-h')) { console.log(START_HELP); process.exit(0) }
    // `--device-dump[=<file>]`: the daemon (this process with -f, else the detached child, which inherits
    // the environment) records every frame to/from a paired Autonomous device — see lib/autonomous-device/dump.ts.
    const dump = flags.find((f) => f === '--device-dump' || f.startsWith('--device-dump='))
    // Checked where it resolves: a relative file typed in a folder on another computer is on it too.
    const dumpFile = dump?.startsWith('--device-dump=') ? resolve(dump.slice('--device-dump='.length)) : null
    if (dumpFile !== null && refusedPath(dumpFile)) onError(new LocalPathRefused('--device-dump'))
    if (dump) process.env.HARNESS_DEVICE_DUMP = dumpFile ?? '1'
    startCommand(foreground, repair, flags.includes('--if-down'), flags.includes(AT_LOGON_FLAG), flags.includes('--restart'))
      .catch(foreground ? failForegroundStart : onError)
    break
  }
  case 'join':
    console.error('`harness join` has been removed. Run `harness start`.')
    process.exit(1)
  // The bundle starts these three without loading this file (entry.ts); from the sources they come here.
  case '__harnessd': // internal: the master `harness start` launches; it runs and supervises `__run`
    startMaster({ scriptPath: SCRIPT_PATH })
    break
  case '__harnessd-probe': // internal: a master about to re-execute on this bundle asks it first (harnessd/reexec.ts)
    process.exitCode = probeThisMaster()
    break
  case '__service': // internal: a service harnessd's master runs in its own process (serviceProcess.ts)
    void startServiceProcess(rest[0])
    break
  case '__run': // internal: the detached daemon child reads the durable SSO session — or runs without one
    // From the sources: cli.js and the lean bundle start it in coreProcess.ts without loading this file.
    startCoreProcess(SCRIPT_PATH)
    break
  case 'autonomous-device':
    runAutonomousDeviceCommand(rest, env.ADAPTER_DATA_DIR, daemonPort()).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'hardware': {
    const daemon: DevicesClientDeps = {
      port: daemonPort(),
      machineId: async () => (await runningDaemonStatus())?.machineId ?? null,
      connect: (url, headers) => new NewCommandSocket(url, { headers }),
    }
    const run = rest[0] === 'watch'
      ? runDialWatch(rest.slice(1), { ...daemon, stdin: process.stdin, print: (line) => console.log(line), printError: (line) => console.error(line) })
      : runDevicesCommand(rest, daemon)
    run.then(code => { process.exitCode = code }).catch(onError)
    break
  }
  case 'pair':
    pairCommand(args[0]).catch(onError)
    break
  case 'browser-link':
  case 'e2ee-link':
    // Browser setup links served the retired web client. Said plainly rather than falling to "unknown
    // command", for anyone following an old doc.
    console.error(`\n  ✗ harness ${cmd} was removed: the web client is retired. Use the desktop or phone app.\n`)
    process.exit(1)
  case 'pairings':
    pairingsCommand().catch(onError)
    break
  case 'grid':
    if (args[0] === 'logout') gridLogoutCommand(withoutFirst(rest, 'logout')).catch(onError)
    else if (args[0] === 'env') gridEnvCommand(args[1]).catch(onError)
    else { console.error(`Unknown command: grid ${args[0] ?? ''}`); usage(1) }
    break
  case 'dsh':
    dshCommand(args[0], args[0] === undefined ? rest : withoutFirst(rest, args[0]))
      .then((code) => { process.exitCode = code })
      .catch(onError)
    break
  case 'api':
    apiCommand(rest, new ApiConnections(env.ADAPTER_DATA_DIR))
      .then(code => { process.exitCode = code }).catch(onError)
    break
  case 'connections':
    connectionsCommand(rest).then(code => { process.exitCode = code }).catch(onError)
    break
  case 'new':
    // `rest`, not args/flags: a first message and a folder are words in the order they were typed.
    newCommand({
      argv: rest,
      cwd: process.cwd(),
      home: accountHome(),
      port: daemonPort(),
      localMachineId: wantedDaemonIdentity(),
      daemonRunning: isDaemonRunning, unreachable: () => daemonUnreachableText(),
      listMachines: usableMachines,
      connect: (url, headers) => new NewCommandSocket(url, { headers }),
      output: (line) => console.log(line),
      error: (line) => console.error(line),
      origin: () => agentOrigin(),
    }).then((code) => { process.exitCode = code }).catch(onError)
    break
  case 'ensure': {
    // A program's own harness, kept across its tasks (#4393): `harness new`'s own launch, behind the program's token,
    // with the daemon started first when it is down (lib/programDaemon.ts).
    const tokenAt = rest.indexOf('--program-token-file')
    const withToken = tokenAt >= 0 && rest[tokenAt + 1] !== undefined
    ensureCommand(rest, {
      machines: usableMachines,
      ...(withToken ? { daemonUp: () => ensureDaemonForProgram(env.ADAPTER_DATA_DIR, env.PORT) } : {}),
      create: async (argv) => {
        const lines: string[] = []
        const code = await newCommand({
          argv, cwd: process.cwd(), home: accountHome(), port: daemonPort(), localMachineId: wantedDaemonIdentity(),
          daemonRunning: isDaemonRunning, unreachable: () => daemonUnreachableText(), listMachines: usableMachines,
          connect: (url, headers) => new NewCommandSocket(url, { headers }),
          output: (line) => lines.push(line), error: (line) => lines.push(line),
        })
        return { code, lines }
      },
    }).then((code) => { process.exitCode = code }).catch(onError)
    break
  }
  case 'shell-launch':
    import('./shellLaunch.js').then(({ shellLaunch }) => shellLaunch(rest)).then((code) => { process.exitCode = code }).catch(onError)
    break
  case 'tui':
    tuiCommand(rest, { port: env.PORT, dataDir: env.ADAPTER_DATA_DIR, identity: wantedDaemonIdentity }).then((code) => { process.exitCode = code }).catch(onError)
    break
  case 'remote':
    remoteCommand({
      tmuxPane: sendPane(process.env),
      localMachineId: wantedDaemonIdentity(),
      port: daemonPort(),
      daemonRunning: isDaemonRunning, unreachable: () => daemonUnreachableText(),
      listMachines: ownedMachines,
      isLinked: (machineId) => new MachinePeerStore().get(machineId) !== null,
      link: (machineId, password) => linkMachineWithPassword(machineId, password),
      promptPassword,
      input: process.stdin,
      output: process.stdout,
      error: (line) => console.error(line),
    }).then((code) => { process.exitCode = code }).catch(onError)
    break
  case 'search':
    process.exitCode = searchCommand({
      argv: rest,
      dataDir: env.ADAPTER_DATA_DIR,
      output: (line) => console.log(line),
      error: (line) => console.error(line),
      color: process.stdout.isTTY === true,
    })
    break
  case 'e2e':
    // The grid-switch e2e: a fresh agent moved subscription -> grid -> back home with the person's
    // tool + MCP, leaving a review bundle. Env-driven (see src/e2e/runGridSwitchTrace.ts); the
    // relay-side reviewer (opencode `e2e-watchdog`) lives with the relay, in autonomous-grid-cli.
    // Shipped with the CLI, so it is always the daemon's own version that drives the daemon.
    if (args[0] === 'grid-switch') {
      import('./e2e/runGridSwitchTrace.js')
        .then(({ runGridSwitch }) => runGridSwitch())
        .then((r) => { process.exitCode = r.error || r.stuck ? 1 : 0 })
        .catch(onError)
    } else if (args[0] === 'plan') {
      import('./e2e/plan.js').then(({ planCommand }) => planCommand(flags.includes('--json'))).catch(onError)
    } else { console.error(`Unknown command: e2e ${args[0] ?? ''} (grid-switch | plan)`); usage(1) }
    break
  case 'machines':
    if (!args[0]) machinesListCommand(flags.includes('--json')).catch(onError)
    else if (args[0] === 'list') machinesListCommand(flags.includes('--json')).catch(onError)
    else if (args[0] === 'delete' || args[0] === 'rm') {
      machinesDeleteCommand(args[1], flags.includes('--yes')).catch(onError)
    } else if (args[0] === 'engines') {
      // The raw words after `engines`: `--engine <name>` takes a value the args/flags split would separate.
      import('./lib/machineEngines.js')
        .then(({ runMachinesEngines }) => runMachinesEngines(rest.slice(rest.indexOf('engines') + 1), env.ADAPTER_DATA_DIR, daemonPort()))
        .then((code) => { process.exitCode = code })
        .catch(onError)
    } else { console.error(`Unknown command: machines ${args[0]}`); usage(1) }
    break
  case 'link':
    // `--name=<label>` as one token: the argv split above would take a space-separated value for
    // the positional machine id, and a machine's display name routinely contains spaces.
    if (args[0] === 'connect') {
      const displayName = flags.find((flag) => flag.startsWith('--name='))?.slice('--name='.length)
      linkConnectCommand(args[1], flags.includes('--stdin'), flags.includes('--json'), displayName).catch(onError)
    }
    else if (args[0] === 'list') linkListCommand().catch(onError)
    else if (args[0] === 'unlink') linkUnlinkCommand(args[1]).catch(onError)
    else { console.error(`Unknown command: link ${args[0] ?? ''}`); usage(1) }
    break
  case 'group':
    groupCommand(args[0], args[1], flags.includes('--json')).catch(onError)
    break
  case 'devices':
    devicesCommand(args[0], args[1], flags).catch(onError)
    break
  case 'device':
    runDeviceCommand(rest, {
      dataDir: env.ADAPTER_DATA_DIR,
      home: accountHome(),
      port: daemonPort(),
      platform: process.platform,
      stdin: process.stdin,
      claude: claudeRun,
      orcaHomes: () => readOrcaHomes(orcaHomesDeps()).then((read) => read.homes.claude),
      claudeIn: claudeRunIn,
      claudeFiles: carriedClaudePlugin,
      defaultClaudeHome: dirname(env.CLAUDE_PROJECTS_DIR),
      codexHome: env.CODEX_HOME,
      codex: () => codexInstalled() !== null,
      codexIn: codexRunIn,
      vscode: vscodeExtensionDeps,
      orca: orcaPluginRun,
      env: process.env,
      cwd: process.cwd(),
      write: writeStdoutLine,
      out: (line) => console.log(line),
      err: (line) => console.error(line),
    }).then((code) => { process.exitCode = code }).catch(onError)
    break
  case 'eye':
    // An agent in a Harness pane asks the Eye to see or hear the device under test (eye/command.ts).
    runEye(rest, {
      dataDir: env.ADAPTER_DATA_DIR,
      env: process.env,
      out: (line) => console.log(line),
      err: (line) => console.error(line),
    }).then((code) => { process.exitCode = code }).catch(onError)
    break
  case 'remote-password':
    if (args[0] === 'set') remotePasswordSetCommand(flags.includes('--json'), flags.includes('--stdin')).catch(onError)
    else if (args[0] === 'clear') remotePasswordClearCommand(flags.includes('--json')).catch(onError)
    else if (args[0] === 'status') remotePasswordStatusCommand(flags.includes('--json')).catch(onError)
    else { console.error(`Unknown command: remote-password ${args[0] ?? ''}`); usage(1) }
    break
  case 'unpair':
    unpairCommand(args[0], flags.includes('--all') || flags.includes('-a')).catch(onError)
    break
  // Hidden deprecated aliases (superseded by pairings / unpair) — kept so early scripts don't break.
  case 'pairs':
  case 'list-pairs':
    console.error(`(note: "${cmd}" is deprecated — use "harness pairings")`)
    pairingsCommand().catch(onError)
    break
  case 'revoke':
    console.error('(note: "revoke" is deprecated — use "harness unpair <#|fingerprint>")')
    unpairCommand(args[0], false).catch(onError)
    break
  case 'revoke-all':
    console.error('(note: "revoke-all" is deprecated — use "harness unpair --all")')
    unpairCommand(undefined, true).catch(onError)
    break
  case 'stop':
    stop().catch(onError)
    break
  case 'service':
    serviceCommand(rest, serviceCommandDeps({ relaunch: () => launch(false), tildify }))
      .then((code) => { process.exitCode = code }).catch(onError)
    break
  case '__remove-team-account': // internal: Desktop asks the person, then runs this hidden (team/remove.ts)
    import('./team/remove.js')
      .then(async ({ removeTeamAccount, teamRemovalDeps }) => {
        const result = await removeTeamAccount(teamRemovalDeps())
        console.log(JSON.stringify(result))
        process.exitCode = result.ok ? 0 : 1
      }).catch(onError)
    break
  case 'reset':
    resetCommand().catch(onError)
    break
  case 'uninstall':
    // Loaded only here: the engines' hook declarations and the Windows helpers are not every command's. Exits as soon
    // as it is done, because on Windows the last step waits for this process to end before it deletes its node.exe.
    Promise.all([import('./lib/uninstall/command.js'), import('./lib/uninstall/deps.js')])
      .then(async ([{ uninstallCommand }, { uninstallDeps }]) => uninstallCommand(rest, await uninstallDeps({ tildify, ask: askLine })))
      .then((code) => process.exit(code))
      // Not onError, whose "Failed to start adapter" is another command's. uninstallCommand reports every error once its
      // steps have begun, so what reaches here came before the first one: loading the command or reading this computer.
      // Written at once, as the command's own lines are (uninstall/deps.ts): process.exit drops what a pipe has not taken.
      .catch((error: unknown) => {
        try { writeSync(2, `✗ harness uninstall could not start (${error instanceof Error ? error.message : String(error)}). Nothing was removed.\n`) } catch { /* no stderr */ }
        process.exit(1)
      })
    break
  case 'status':
    status().catch(onError)
    break
  case 'hooks': // loaded only here: the engines' hook declarations are not every command's
    import('./engines/hooksCommand.js').then(({ hooksCommand }) => { process.exitCode = hooksCommand(args[0], daemonPort()) }).catch(onError)
    break
  case 'logs':
    if (args[0] === 'export') {
      logsExportCommand({
        args: rest, logsDir: env.HARNESS_LOGS_DIR, dataDir: env.ADAPTER_DATA_DIR, version: VERSION, home: accountHome(),
        cwd: process.cwd(), now: new Date(), machineId: readAuthSession()?.machineId,
        facts: () => collectBundleFacts({
          self: [process.execPath, ...process.execArgv, process.argv[1]], platform: process.platform, home: accountHome(),
          env: process.env, nodeVersion: process.version, osRelease: release(), exists: existsSync, run: runCommand,
        }),
        out: (line) => console.log(line),
      }).then(() => process.exit(0)).catch(onError)
    } else { console.error(`Unknown command: logs ${args[0] ?? ''}`); usage(1) }
    break
  case 'flash':
    // Everything after `flash` belongs to the flasher, not to us — see lib/flash.ts on why the flags
    // are not parsed here. Its exit code is ours, so `harness flash --detect-only` works in a script.
    flashCommand(process.argv.slice(3))
      .then((code) => { process.exitCode = code })
      .catch(onError)
    break
  default:
    console.error(`Unknown command: ${cmd}`)
    usage(1)
}
