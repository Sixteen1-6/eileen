# Eileen Mesh

This branch starts at OpenHarness main `e03f8ba34a609904f3be3755079aa40c55e6ceb4`. The original MIT notice remains in `LICENSE`. Import the reviewed series with git subtree. Only an owner-approved change advances the pin.

## Not done yet

- The Autonomous, OpenHarness and Harness names, application identifiers, icons, wordmarks and logos remain. So do links to the upstream GitHub repository in package metadata, plugin manifests and docs.
- Pairing through Eileen's own relay and the supervisor integration belong to M2 and M3.
- `README.md` and `docs/` still describe the company's accounts, sign-in, Store, Hub, shared links, subscriptions and voice service. `README.md` still says recorded voice goes to the company's server and Deepgram. No code path does that now. Its images point at the removed README media. Rewrite these docs with the names.
- The desktop's Hub screens (`desktop/lib/community/`) and shared link screens (`desktop/lib/sharing/`) remain. Their daemon routes and server are gone, so they can do nothing. Remove them once Flutter tests can run.
- The desktop Store page loads screenshots by HTTPS from the upstream GitHub repository. 46 `store.json` files list such URLs. GitHub is not a company host, but the app makes the request outside the daemon's guard. Bundle the pictures or drop them.
- Flutter is not installed on the machine that made this series. The desktop and mobile analysis and tests did not run, so the edited Dart files are not compiled or tested.
- License review: the 96 npm entries in `eileen/license-review.txt`, and three Store agents whose setup fetches outside code: `juce-agent-toolkit` (JUCE, AGPL-3.0 or commercial), `trailofbits-skills` (plugins under CC BY-SA 4.0, and Semgrep) and `remotion` (the Remotion License).
- `scripts/tests`, the upstream CI planner's and release scripts' tests, fails where it names the removed `backend/`, `website/` and README media and does not place `eileen/`, `NOTICE` or `EILEEN.md`. Mesh does not use the upstream workflows. Either remove `.github/workflows/` and the planner together, or teach the planner the Mesh tree.
- The network guard covers Node sockets in the CLI and daemon. It does not cover the Flutter apps, the Rust binaries or programs that the daemon starts.

## Settings

Every CLI and daemon process reads `eileen/settings.mjs` through `cli/src/config/env.ts`. Set `BACKEND_WS_URL` to a WebSocket origin in the process environment or the explicit `HARNESS_ENV_FILE`. It defaults to empty. A configured address reserves the transport for M2. No account server is required.

| Setting | Value | Purpose |
| --- | --- | --- |
| `BACKEND_WS_URL` | empty | No default relay |
| `WEB_URL` | empty | No web client |
| `HARNESS_BILLING_ENABLED` | false | Off. Only the removed server consumed it |
| `ADAPTER_UPDATE_DISABLE` | true | No managed update worker |
| `ADAPTER_UPDATE_URL`, `ADAPTER_RUNTIME_METADATA_URL`, `ADAPTER_GRID_RUNTIME_METADATA_URL`, `HARNESS_TUI_MANIFEST_URL` | empty | No release manifests |
| `DISABLE_GRID_INSTALL` | true | No Grid bootstrap |
| `CABLE_DISABLE`, `CABLE_FW_DISABLE` | true | Exclude the device and its OTA checks |
| `CABLE_FW_MANIFEST_URL`, `CABLE_STT_PATH` | empty | No firmware or transcription targets |
| `VOICE_ROUTE_MODEL`, `ORI_VOICE_ROUTE_MODEL` | empty | No voice classifiers |
| `TERMINAL_P2P_FORCE_RELAY` | false | No forced TURN path |
| `HARNESS_STORE_CATALOG_URL` | empty | No Store mirror |
| `GIT_ALLOW_PROTOCOL` | file | Applies only to Store installs |
| `HARNESS_API_URL` | desktop loopback | The phone has no default server |
| `HARNESS_INSTALL_BASE` | empty | The Rust installer requires an explicit manifest |
| `HARNESS_METADATA_URL`, `HARNESS_RUNTIME_METADATA_URL`, `HARNESS_TMUX_METADATA_URL`, `HARNESS_GRID_METADATA_URL` | empty | No installer download defaults |

## What runs locally

The daemon starts signed out. A relay setting accepts only a `ws` or `wss` origin without credentials, a path, a query or a fragment. Nothing forwards an account token to the relay. The protocol for pairing and relaying encrypted messages comes in M2.

The Node entry points load `eileen/network.mjs` before loading their clients. The guard permits IPC, loopback, private and link-local addresses, mDNS and TCP to the configured relay host and port. Public destinations are rejected before the socket resolves a name. The default STUN selector sends no probes. The guard covers Node TCP and UDP sockets. It is not an operating system sandbox for separate programs such as a user's agent CLI.

The packaged Store index is local. Git installs accept local sources only. Some old instructions, build fixtures, screen links and release scripts use reserved `.invalid` placeholders. They cannot reach the former company service. The upstream workflows are not a Mesh release process.

## Licensing and checks

The MIT notice is in `NOTICE`. The Strudel and Comfy integrations contain permissive wrappers. Their upstream code was fetched separately, so the pins and installation steps are gone. The same applies to SUMO in SimSkill and Icarus Verilog in the Yosys tools. Features that relied on those external tools will need compatible local software. The cover manifest omits Blender and KiCad (CC BY), Bonsai and OpenSCAD (GPL), and FreeCAD (LGPL).

From the fork on Node 24, `node eileen/check.mjs` checks the upstream diff, runs the source and npm checks and runs the CLI build, type check and tests. `node eileen/audit.mjs --hosts` lists hosts in tracked text. It skips private key and environment files except example settings.

The audit checks npm licenses against the parent repository's `deny.toml` allow list. It accepts a permitted option in a dual license. It fails on a disallowed GPL family or EPL-2.0 dependency and on new or changed entries outside the list. It reports each unchanged exception at the pin for review. A clean diff does not clear these packages for redistribution.

Eileen's Node lane runs `node mesh/eileen/license-check.mjs` from the parent repository, where the pinned upstream commit is not in the history. That check reads the kept lockfiles, the same ones the audit reads, and needs no git history. Inside Eileen it takes the allow list from the parent's `deny.toml`. In the fork it uses the copy in `eileen/audit.mjs`, and its test checks that copy against the parent's list when the tree sits in Eileen. It fails on a disallowed GPL family or EPL-2.0 dependency, on an entry outside the allow list that `eileen/license-review.txt` does not record at the same version and integrity, and on a recorded line that no longer matches a lockfile. After reviewing a new or changed entry, `node eileen/license-check.mjs --record` rewrites the list. It refuses to record a disallowed license. `eileen/check.mjs` runs it after the audit.

Of 1,674 lockfile entries, **96 upstream entries need license review**. Those include 66 MPL-2.0 entries (including the CLI's transitive `mediabunny` and test dependencies), 6 BlueOak, 6 referring to a separate license file, 3 Remotion, 2 Python-2.0, 2 CC BY, one EPL-1.0 and one labeled BSL. Nine have no declaration (jStat and eight Remotion entries). `eileen/license-review.txt` lists each of them. These counts include development tools and platform variants in packages kept in the tree. The cover exclusions concern the artwork. No new runtime dependency was added.

To review a new release, run `node eileen/update.ts <upstream-sha>` in the fork with the upstream commit already available locally. It applies each patch to a detached worktree, reports conflicts by commit and file and runs the Node lane after a clean replay. It leaves the worktree for review. It never fetches, pushes or moves the branches. Check the host list and the reasons below against the new pin before accepting a replay.

## Removed paths

Upstream's README media: the GIFs of the company's product, its device and the Store harnesses that `README.md` shows, and the scripts and scenes that render them. They were 39 MiB of the tree. No kept code or build reads them. Of the tests, only upstream's CI tooling test `scripts/tests/test_ci_imports.py` names `build.py`, among the `scripts/tests` failures under "Not done yet". `README.md` links them until its rewrite.

- `.github/assets/readme/.gitignore`
- `.github/assets/readme/README.md`
- `.github/assets/readme/agents.gif`
- `.github/assets/readme/beyond/blender.gif`
- `.github/assets/readme/beyond/circuitjs.gif`
- `.github/assets/readme/beyond/godogen.gif`
- `.github/assets/readme/beyond/mujoco.gif`
- `.github/assets/readme/beyond/rdkit.gif`
- `.github/assets/readme/beyond/strudel.gif`
- `.github/assets/readme/beyond/typst.gif`
- `.github/assets/readme/build.py`
- `.github/assets/readme/connect/cloudflare.gif`
- `.github/assets/readme/connect/direct.gif`
- `.github/assets/readme/connect/relay.gif`
- `.github/assets/readme/device.gif`
- `.github/assets/readme/e2ee.gif`
- `.github/assets/readme/keyboard.gif`
- `.github/assets/readme/machines.gif`
- `.github/assets/readme/render.mjs`
- `.github/assets/readme/scenes/index.html`
- `.github/assets/readme/site.mjs`

Company server, accounts and database. M2 supplies a separate relay.

- `backend/.dockerignore`
- `backend/.env.example`
- `backend/.gitignore`
- `backend/AGENTS.md`
- `backend/CLAUDE.md`
- `backend/Dockerfile`
- `backend/Dockerfile.k8s`
- `backend/README.md`
- `backend/build.mjs`
- `backend/docker-compose.yml`
- `backend/ecosystem.config.cjs`
- `backend/ecosystem.config.cjs.docker`
- `backend/integration/agentMessageTabLeaders.test.ts`
- `backend/integration/atlasSnapshot.test.ts`
- `backend/integration/ci-durations.json`
- `backend/integration/communityReports.test.ts`
- `backend/integration/dialUsageReview.test.ts`
- `backend/integration/harnessSharesIndexPlan.test.ts`
- `backend/integration/oldDeviceHello.test-support.ts`
- `backend/integration/oldDeviceHello.test.ts`
- `backend/integration/oldUsageServer.test-support.ts`
- `backend/integration/plans.test-support.ts`
- `backend/integration/prismaQueryTiming.test.ts`
- `backend/integration/productUsageConflicts.test.ts`
- `backend/integration/productUsageReceipts.test.ts`
- `backend/integration/pushDevices.test.ts`
- `backend/integration/queryStats.test.ts`
- `backend/integration/schemaRelease.test.ts`
- `backend/integration/secondaryReads.test.ts`
- `backend/integration/shareRaces.test.ts`
- `backend/integration/swarmDataRemoval.test.ts`
- `backend/integration/workerIndexPlans.test.ts`
- `backend/package-lock.json`
- `backend/package.json`
- `backend/pnpm-lock.yaml`
- `backend/prisma/schema.prisma`
- `backend/scripts/atlas-snapshot.ts`
- `backend/scripts/fake-cursor-adapter.mjs`
- `backend/scripts/lib/e2ee-core.mjs`
- `backend/scripts/metrics-overhead.ts`
- `backend/scripts/redis-tests-ran.mjs`
- `backend/scripts/release-be.sh`
- `backend/scripts/terminal-local-db-fixture.mjs`
- `backend/src/analytics/dailyDialReview.test.ts`
- `backend/src/analytics/dailyDialReview.ts`
- `backend/src/analytics/dailyHubUsage.test.ts`
- `backend/src/analytics/dailyHubUsage.ts`
- `backend/src/analytics/dailyProductPeople.test.ts`
- `backend/src/analytics/dailyProductPeople.ts`
- `backend/src/analytics/dailyProductReview.test.ts`
- `backend/src/analytics/dailyProductReview.ts`
- `backend/src/analytics/dailyProductUsage.test.ts`
- `backend/src/analytics/dailyProductUsage.ts`
- `backend/src/analytics/peopleCounters.test.ts`
- `backend/src/analytics/peopleCounters.ts`
- `backend/src/analytics/productHealth.test.ts`
- `backend/src/analytics/productHealth.ts`
- `backend/src/analytics/productUsage.test.ts`
- `backend/src/analytics/productUsage.ts`
- `backend/src/analytics/readProductUsage.test.ts`
- `backend/src/analytics/readProductUsage.ts`
- `backend/src/analytics/standalone.test.ts`
- `backend/src/config/env.ts`
- `backend/src/connectorAppsImport.ts`
- `backend/src/errors/AppError.ts`
- `backend/src/errors/index.ts`
- `backend/src/lib/accountName.test.ts`
- `backend/src/lib/accountName.ts`
- `backend/src/lib/adapterAccountPushes.test.ts`
- `backend/src/lib/adapterAccountPushes.ts`
- `backend/src/lib/adapterMachineWrites.test.ts`
- `backend/src/lib/adapterRoutes.test.ts`
- `backend/src/lib/adapterShortTurns.test.ts`
- `backend/src/lib/adapterTuiPresence.test.ts`
- `backend/src/lib/adapterWs.ts`
- `backend/src/lib/agentMessageShares.test.ts`
- `backend/src/lib/agentMessageShares.ts`
- `backend/src/lib/agentMessages.ts`
- `backend/src/lib/agentMessagesWs.test.ts`
- `backend/src/lib/agentMessagesWs.ts`
- `backend/src/lib/agentTracker.ts`
- `backend/src/lib/analyticsIngest.ts`
- `backend/src/lib/analyticsQuery.test.ts`
- `backend/src/lib/analyticsQuery.ts`
- `backend/src/lib/appTargetCache.ts`
- `backend/src/lib/appTunnel.ts`
- `backend/src/lib/autonomousBff.test.ts`
- `backend/src/lib/autonomousBff.ts`
- `backend/src/lib/autonomousCampaign.ts`
- `backend/src/lib/autonomousEnvironment.ts`
- `backend/src/lib/backendOnlyFrames.test.ts`
- `backend/src/lib/backendOnlyFrames.ts`
- `backend/src/lib/billingPlanMetadata.test.ts`
- `backend/src/lib/billingPlanMetadata.ts`
- `backend/src/lib/billingState.test.ts`
- `backend/src/lib/billingState.ts`
- `backend/src/lib/bus.test.ts`
- `backend/src/lib/bus.ts`
- `backend/src/lib/chunkSweep.test.ts`
- `backend/src/lib/chunkSweep.ts`
- `backend/src/lib/ciShards.test-support.ts`
- `backend/src/lib/ciShards.test.ts`
- `backend/src/lib/circuitBreaker.test.ts`
- `backend/src/lib/circuitBreaker.ts`
- `backend/src/lib/clientGeo.test.ts`
- `backend/src/lib/clientGeo.ts`
- `backend/src/lib/clientVersion.test.ts`
- `backend/src/lib/clientVersion.ts`
- `backend/src/lib/communityAccess.ts`
- `backend/src/lib/communityContract.ts`
- `backend/src/lib/communityFeed.ts`
- `backend/src/lib/communityLikes.ts`
- `backend/src/lib/communityNotifications.ts`
- `backend/src/lib/communityReports.test.ts`
- `backend/src/lib/communityReports.ts`
- `backend/src/lib/communitySlug.ts`
- `backend/src/lib/communityTranslate.test.ts`
- `backend/src/lib/communityTranslate.ts`
- `backend/src/lib/connectorGateway.ts`
- `backend/src/lib/corsOptions.test.ts`
- `backend/src/lib/corsOptions.ts`
- `backend/src/lib/cpuStats.test.ts`
- `backend/src/lib/cpuStats.ts`
- `backend/src/lib/daemonRoster.g.ts`
- `backend/src/lib/daemonsSwitch.test.ts`
- `backend/src/lib/daemonsSwitch.ts`
- `backend/src/lib/dailyTracking.test.ts`
- `backend/src/lib/dailyTracking.ts`
- `backend/src/lib/databaseUrl.test.ts`
- `backend/src/lib/databaseUrl.ts`
- `backend/src/lib/db/communityLikeCounts.test.ts`
- `backend/src/lib/db/communityLikeCounts.ts`
- `backend/src/lib/db/dropCollections.test.ts`
- `backend/src/lib/db/dropCollections.ts`
- `backend/src/lib/db/freeEntitlement.ts`
- `backend/src/lib/db/indexes.test.ts`
- `backend/src/lib/db/indexes.ts`
- `backend/src/lib/db/migrate.test.ts`
- `backend/src/lib/db/migrate.ts`
- `backend/src/lib/db/schemaRelease.ts`
- `backend/src/lib/db/seed.test.ts`
- `backend/src/lib/db/seed.ts`
- `backend/src/lib/db/swarmDataRemoval.test.ts`
- `backend/src/lib/db/swarmDataRemoval.ts`
- `backend/src/lib/db/swarmFiles.test.ts`
- `backend/src/lib/db/swarmFiles.ts`
- `backend/src/lib/deepgram.ts`
- `backend/src/lib/deepgramLangs.test.ts`
- `backend/src/lib/deepgramListen.ts`
- `backend/src/lib/deepgramOptOut.test.ts`
- `backend/src/lib/deepgramWav.ts`
- `backend/src/lib/desk.ts`
- `backend/src/lib/devImports.test-support.ts`
- `backend/src/lib/deviceAck.vectors.json`
- `backend/src/lib/deviceAckCore.test.ts`
- `backend/src/lib/deviceAckCore.ts`
- `backend/src/lib/deviceAuth.ts`
- `backend/src/lib/deviceHello.test.ts`
- `backend/src/lib/deviceKeyLog.test.ts`
- `backend/src/lib/deviceKeyLog.ts`
- `backend/src/lib/deviceLog.vectors.json`
- `backend/src/lib/deviceLogCore.test.ts`
- `backend/src/lib/deviceLogCore.ts`
- `backend/src/lib/devicePing.test.ts`
- `backend/src/lib/deviceRevoke.test.ts`
- `backend/src/lib/deviceRevoke.ts`
- `backend/src/lib/deviceWs.ts`
- `backend/src/lib/emptyInList.test-support.ts`
- `backend/src/lib/emptyInList.test.ts`
- `backend/src/lib/engineCpu.test.ts`
- `backend/src/lib/engineCpu.ts`
- `backend/src/lib/experimentalSettings.ts`
- `backend/src/lib/gemini.ts`
- `backend/src/lib/googleSubject.ts`
- `backend/src/lib/gridName.test.ts`
- `backend/src/lib/gridName.ts`
- `backend/src/lib/gridProfile.ts`
- `backend/src/lib/gzipJson.ts`
- `backend/src/lib/harnessAuthCache.test.ts`
- `backend/src/lib/harnessAuthCache.ts`
- `backend/src/lib/harnessLlm.ts`
- `backend/src/lib/harnessSession.test.ts`
- `backend/src/lib/harnessSession.ts`
- `backend/src/lib/harnessTokenFormat.ts`
- `backend/src/lib/hub.test.ts`
- `backend/src/lib/hub.ts`
- `backend/src/lib/hubLiveness.test.ts`
- `backend/src/lib/hubMetricsContract.ts`
- `backend/src/lib/instance.ts`
- `backend/src/lib/jsonBodyParser.test.ts`
- `backend/src/lib/jsonBodyParser.ts`
- `backend/src/lib/lastHour.test.ts`
- `backend/src/lib/lastHour.ts`
- `backend/src/lib/machineAccess.test.ts`
- `backend/src/lib/machineAccess.ts`
- `backend/src/lib/machineCredential.test.ts`
- `backend/src/lib/machineCredential.ts`
- `backend/src/lib/machineLifecycle.test.ts`
- `backend/src/lib/machineLifecycle.ts`
- `backend/src/lib/machineSharePolicy.ts`
- `backend/src/lib/managerWs.test.ts`
- `backend/src/lib/managerWs.ts`
- `backend/src/lib/managers.ts`
- `backend/src/lib/memoryStats.test.ts`
- `backend/src/lib/memoryStats.ts`
- `backend/src/lib/metrics.test.ts`
- `backend/src/lib/metrics.ts`
- `backend/src/lib/noRedis.test-support.ts`
- `backend/src/lib/noRedis.test.ts`
- `backend/src/lib/nodeRole.ts`
- `backend/src/lib/nodeRpc.ts`
- `backend/src/lib/observerWs.test.ts`
- `backend/src/lib/observerWs.ts`
- `backend/src/lib/orderedInbox.test.ts`
- `backend/src/lib/orderedInbox.ts`
- `backend/src/lib/p2pSignaling.test.ts`
- `backend/src/lib/p2pSignaling.ts`
- `backend/src/lib/password.ts`
- `backend/src/lib/prisma.test.ts`
- `backend/src/lib/prisma.ts`
- `backend/src/lib/productUsage.test.ts`
- `backend/src/lib/productUsage.ts`
- `backend/src/lib/productUsageBatch.test.ts`
- `backend/src/lib/productUsageBatch.ts`
- `backend/src/lib/productUsageReceiptSweep.test.ts`
- `backend/src/lib/productUsageReceiptSweep.ts`
- `backend/src/lib/productUsageRelay.test.ts`
- `backend/src/lib/productUsageRelay.ts`
- `backend/src/lib/productUsageWrite.test.ts`
- `backend/src/lib/productUsageWrite.ts`
- `backend/src/lib/productionBuild.test.ts`
- `backend/src/lib/provider/client.ts`
- `backend/src/lib/provider/events.test.ts`
- `backend/src/lib/provider/events.ts`
- `backend/src/lib/provider/history.ts`
- `backend/src/lib/provider/recap.test.ts`
- `backend/src/lib/provider/recap.ts`
- `backend/src/lib/providerLink.e2e.test.ts`
- `backend/src/lib/providerLink.realProvider.e2e.test.ts`
- `backend/src/lib/providerLink.ts`
- `backend/src/lib/providerProbe.ts`
- `backend/src/lib/providerUrl.test.ts`
- `backend/src/lib/providerUrl.ts`
- `backend/src/lib/provision.ts`
- `backend/src/lib/publicEmailDomains.test.ts`
- `backend/src/lib/publicEmailDomains.ts`
- `backend/src/lib/queryRecorder.test-support.ts`
- `backend/src/lib/queryStats.test.ts`
- `backend/src/lib/queryStats.ts`
- `backend/src/lib/rateLimit.test.ts`
- `backend/src/lib/rateLimit.ts`
- `backend/src/lib/readiness.test.ts`
- `backend/src/lib/readiness.ts`
- `backend/src/lib/redisGuard.test.ts`
- `backend/src/lib/redisGuard.ts`
- `backend/src/lib/redisRateCounter.test.ts`
- `backend/src/lib/redisRateCounter.ts`
- `backend/src/lib/registry.test.ts`
- `backend/src/lib/registry.ts`
- `backend/src/lib/relayStats.test.ts`
- `backend/src/lib/relayStats.ts`
- `backend/src/lib/routeLatency.test.ts`
- `backend/src/lib/routeLatency.ts`
- `backend/src/lib/selfProfile.test.ts`
- `backend/src/lib/selfProfile.ts`
- `backend/src/lib/shortTurnGuard.test.ts`
- `backend/src/lib/shortTurnGuard.ts`
- `backend/src/lib/signInAttribution.test.ts`
- `backend/src/lib/signInAttribution.ts`
- `backend/src/lib/sso.test.ts`
- `backend/src/lib/sso.ts`
- `backend/src/lib/ssoAuth.identityOff.test.ts`
- `backend/src/lib/ssoAuth.resilience.test.ts`
- `backend/src/lib/ssoAuth.test.ts`
- `backend/src/lib/ssoAuth.ts`
- `backend/src/lib/ssoAuth.userReads.test.ts`
- `backend/src/lib/ssoEntryPoint.test.ts`
- `backend/src/lib/ssoProfileCache.test.ts`
- `backend/src/lib/ssoProfileCache.ts`
- `backend/src/lib/ssoProvider.test.ts`
- `backend/src/lib/ssoSession.test.ts`
- `backend/src/lib/ssoSession.ts`
- `backend/src/lib/stt.ts`
- `backend/src/lib/sttTimeout.test.ts`
- `backend/src/lib/sttTimeout.ts`
- `backend/src/lib/subdomainProxy.ts`
- `backend/src/lib/terminalBinary.test.ts`
- `backend/src/lib/terminalBinary.ts`
- `backend/src/lib/terminalRelay.test.ts`
- `backend/src/lib/terminalRelay.ts`
- `backend/src/lib/terminalRoute.test.ts`
- `backend/src/lib/terminalRoute.ts`
- `backend/src/lib/terminalRouteRedis.test.ts`
- `backend/src/lib/terminalRouting.test.ts`
- `backend/src/lib/tunnel.ts`
- `backend/src/lib/turnCredentials.test.ts`
- `backend/src/lib/turnCredentials.ts`
- `backend/src/lib/upsertRace.ts`
- `backend/src/lib/voiceBudget.test.ts`
- `backend/src/lib/voiceBudget.ts`
- `backend/src/lib/voiceQuota.test.ts`
- `backend/src/lib/voiceQuota.ts`
- `backend/src/lib/voiceUsage.test.ts`
- `backend/src/lib/voiceUsage.ts`
- `backend/src/lib/wav.ts`
- `backend/src/lib/webAccountPushes.test.ts`
- `backend/src/lib/webAccountPushes.ts`
- `backend/src/lib/webWs.test.ts`
- `backend/src/lib/webWs.ts`
- `backend/src/lib/webWsBrowser.test.ts`
- `backend/src/lib/webWsDevices.test.ts`
- `backend/src/lib/webWsFeeds.test.ts`
- `backend/src/lib/webWsHarnessWatch.test.ts`
- `backend/src/lib/webWsOffline.test.ts`
- `backend/src/lib/windowLimiter.ts`
- `backend/src/lib/wsAttribution.test.ts`
- `backend/src/lib/wsAttribution.ts`
- `backend/src/lib/wsSend.test.ts`
- `backend/src/lib/wsSend.ts`
- `backend/src/lib/wsServer.test.ts`
- `backend/src/lib/wsServer.ts`
- `backend/src/lib/zoo.drops.test.ts`
- `backend/src/lib/zoo.earn.test.ts`
- `backend/src/lib/zoo.edges.test.ts`
- `backend/src/lib/zoo.historyDraw.test.ts`
- `backend/src/lib/zoo.hold.test.ts`
- `backend/src/lib/zoo.lesson.test.ts`
- `backend/src/lib/zoo.stats.test.ts`
- `backend/src/lib/zoo.test.ts`
- `backend/src/lib/zoo.ts`
- `backend/src/lib/zooTraits.test.ts`
- `backend/src/lib/zooTraits.ts`
- `backend/src/middlewares/authMiddleware.test.ts`
- `backend/src/middlewares/authMiddleware.ts`
- `backend/src/middlewares/errorHandler.test.ts`
- `backend/src/middlewares/errorHandler.ts`
- `backend/src/middlewares/index.ts`
- `backend/src/middlewares/routeRateLimit.test.ts`
- `backend/src/middlewares/routeRateLimit.ts`
- `backend/src/middlewares/securityHeaders.ts`
- `backend/src/middlewares/validation.test.ts`
- `backend/src/middlewares/validation.ts`
- `backend/src/productUsageReport.ts`
- `backend/src/push/devices.ts`
- `backend/src/routes/agentMessages.test.ts`
- `backend/src/routes/agentMessages.ts`
- `backend/src/routes/agentRoute.test.ts`
- `backend/src/routes/agentRoute.ts`
- `backend/src/routes/analytics.ts`
- `backend/src/routes/apps.ts`
- `backend/src/routes/auth.ts`
- `backend/src/routes/authMe.test.ts`
- `backend/src/routes/community.test.ts`
- `backend/src/routes/community.ts`
- `backend/src/routes/communityComments.ts`
- `backend/src/routes/communityCreators.ts`
- `backend/src/routes/communityEdit.ts`
- `backend/src/routes/communityNotifications.ts`
- `backend/src/routes/communityReports.ts`
- `backend/src/routes/communityTranslate.test.ts`
- `backend/src/routes/communityTranslate.ts`
- `backend/src/routes/connectorVault.test.ts`
- `backend/src/routes/connectorVault.ts`
- `backend/src/routes/connectors.test.ts`
- `backend/src/routes/connectors.ts`
- `backend/src/routes/control.test.ts`
- `backend/src/routes/control.ts`
- `backend/src/routes/cursor.test.ts`
- `backend/src/routes/cursor.ts`
- `backend/src/routes/desk.test.ts`
- `backend/src/routes/desk.ts`
- `backend/src/routes/deviceAuth.ts`
- `backend/src/routes/deviceKeys.test.ts`
- `backend/src/routes/deviceKeys.ts`
- `backend/src/routes/devices.ts`
- `backend/src/routes/experimentalSettings.test.ts`
- `backend/src/routes/experimentalSettings.ts`
- `backend/src/routes/fixtures/README.md`
- `backend/src/routes/fixtures/gridProfile.contract.json`
- `backend/src/routes/gone.test.ts`
- `backend/src/routes/gone.ts`
- `backend/src/routes/grid.ts`
- `backend/src/routes/gridProfile.test.ts`
- `backend/src/routes/harnessLinks.test.ts`
- `backend/src/routes/harnessLinks.ts`
- `backend/src/routes/harnessShares.test.ts`
- `backend/src/routes/harnessShares.ts`
- `backend/src/routes/health.test.ts`
- `backend/src/routes/health.ts`
- `backend/src/routes/index.ts`
- `backend/src/routes/jevRoute.test.ts`
- `backend/src/routes/jevRoute.ts`
- `backend/src/routes/machineShares.test.ts`
- `backend/src/routes/machineShares.ts`
- `backend/src/routes/machines.ts`
- `backend/src/routes/machinesBillingToken.test.ts`
- `backend/src/routes/mobile.test.ts`
- `backend/src/routes/mobile.ts`
- `backend/src/routes/plans.ts`
- `backend/src/routes/productUsage.test.ts`
- `backend/src/routes/productUsage.ts`
- `backend/src/routes/pushDevices.test.ts`
- `backend/src/routes/pushDevices.ts`
- `backend/src/routes/qrSignIn.test.ts`
- `backend/src/routes/qrSignIn.ts`
- `backend/src/routes/store.test.ts`
- `backend/src/routes/store.ts`
- `backend/src/routes/users.ts`
- `backend/src/routes/voice.test.ts`
- `backend/src/routes/voice.ts`
- `backend/src/routes/zoo.race.test.ts`
- `backend/src/routes/zoo.test.ts`
- `backend/src/routes/zoo.ts`
- `backend/src/server.ts`
- `backend/src/services/DeviceService.test.ts`
- `backend/src/services/DeviceService.ts`
- `backend/src/services/MachineBillingService.test.ts`
- `backend/src/services/MachineBillingService.ts`
- `backend/src/services/MachineBillingWorkerService.test.ts`
- `backend/src/services/MachineBillingWorkerService.ts`
- `backend/src/services/MachineService.billing.test.ts`
- `backend/src/services/MachineService.computer.test.ts`
- `backend/src/services/MachineService.list.test.ts`
- `backend/src/services/MachineService.ts`
- `backend/src/services/ProductUsagePeopleRollupService.test.ts`
- `backend/src/services/ProductUsagePeopleRollupService.ts`
- `backend/src/services/UserService.test.ts`
- `backend/src/services/UserService.ts`
- `backend/src/services/index.ts`
- `backend/src/types/analytics.ts`
- `backend/src/types/dialUsage.test.ts`
- `backend/src/types/dialUsage.ts`
- `backend/src/types/index.ts`
- `backend/src/types/productHealthContract.ts`
- `backend/src/types/productUsage.ts`
- `backend/src/types/productUsageActivity.ts`
- `backend/src/types/productUsageReceipt.ts`
- `backend/src/usageReport.ts`
- `backend/src/utils/async.ts`
- `backend/src/utils/crypto.ts`
- `backend/src/utils/logger.test.ts`
- `backend/src/utils/logger.ts`
- `backend/src/utils/response.ts`
- `backend/src/utils/slug.ts`
- `backend/src/worker.ts`
- `backend/tsconfig.json`
- `backend/vitest.config.ts`
- `backend/vitest.integration.ci.config.ts`
- `backend/vitest.integration.config.ts`

Remove the TUI account gate, handoff and sign-in continuations. Retire the end-to-end fixture requiring a company account.

- `cli/e2e/accountRoutes.e2e.ts`

Remove hosted routing and classifier workers. Preserve local name matching and exercise it with offline fixtures.

- `cli/scripts/route-eval/README.md`
- `cli/scripts/route-eval/collect.mjs`
- `cli/scripts/route-eval/eval.mts`
- `cli/src/lib/jev/jevClient.spec.ts`
- `cli/src/lib/jev/jevClient.ts`
- `cli/src/lib/openrouter.spec.ts`
- `cli/src/lib/openrouter.ts`
- `cli/src/lib/routeApi.spec.ts`
- `cli/src/lib/routeApi.ts`
- `cli/src/lib/routeDecide.spec.ts`
- `cli/src/lib/routeDecide.ts`

Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/core/usageOutcomes.spec.ts`
- `cli/src/core/usageOutcomes.ts`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts.

- `cli/src/gateway/dialUsage.spec.ts`
- `cli/src/gateway/dialUsage.ts`
- `cli/src/gateway/productHealth.spec.ts`
- `cli/src/gateway/productHealth.ts`
- `cli/src/gateway/productUsage.spec.ts`
- `cli/src/gateway/productUsage.ts`
- `cli/src/gateway/reportFailure.spec.ts`
- `cli/src/gateway/reportFailure.ts`
- `cli/src/gateway/usageEvents.spec.ts`
- `cli/src/gateway/usageEvents.ts`
- `cli/src/lib/appProductUsageReport.spec.ts`
- `cli/src/lib/appProductUsageReport.ts`
- `cli/src/lib/privacyCommand.spec.ts`
- `cli/src/lib/privacyCommand.ts`
- `cli/src/lib/productUsageSignals.spec.ts`
- `cli/src/lib/productUsageSignals.ts`
- `desktop/lib/measurement/desktop_setup_report.dart`
- `desktop/lib/measurement/setup_preference_store.dart`
- `desktop/lib/measurement/setup_transport.dart`
- `desktop/lib/measurement/setup_usage_choice.dart`
- `mobile/lib/measurement/setup_transport.dart`
- `mobile/lib/measurement/setup_usage_choice.dart`

Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes.

- `cli/src/gateway/share.spec.ts`
- `cli/src/gateway/share.ts`
- `cli/src/sharing/collaboration.spec.ts`
- `cli/src/sharing/collaboration.ts`
- `cli/src/sharing/controlHistory.spec.ts`
- `cli/src/sharing/controlHistory.ts`
- `cli/src/sharing/guestStreams.spec.ts`
- `cli/src/sharing/guestStreams.ts`
- `cli/src/sharing/input.spec.ts`
- `cli/src/sharing/input.ts`
- `cli/src/sharing/owner.spec.ts`
- `cli/src/sharing/owner.ts`
- `cli/src/sharing/relay.spec.ts`
- `cli/src/sharing/relay.ts`
- `cli/src/sharing/rosterGrants.spec.ts`
- `cli/src/sharing/rosterGrants.ts`
- `cli/src/sharing/seams.spec.ts`
- `cli/src/sharing/toolLink.spec.ts`
- `cli/src/sharing/toolLink.ts`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management.

- `cli/src/lib/jsonDriver.spec.ts`
- `cli/src/lib/jsonDriver.ts`
- `cli/src/lib/loginCallback.spec.ts`
- `cli/src/lib/loginCallback.ts`
- `cli/src/lib/loginPage.ts`
- `cli/src/lib/qrSignIn.spec.ts`
- `cli/src/lib/qrSignIn.ts`
- `cli/src/lib/signInMethodPicker.spec.ts`
- `cli/src/lib/signInMethodPicker.ts`
- `cli/src/lib/terminalQr.ts`
- `cli/src/loginForceRace.spec.ts`

Remove the force-update command, disable desktop checks, and keep missing daemon, runtime and TUI manifests offline. Installer tests supply their own fixtures.

- `cli/src/lib/updateCommand.spec.ts`
- `cli/src/lib/updateCommand.ts`
- `cli/src/lib/windows/ptyUpdateCommand.spec.ts`
- `cli/src/lib/windows/ptyUpdateCommand.ts`

Remove window counts and presence reports while preserving the transport heartbeat.

- `cli/src/lib/windowSurfaces.spec.ts`
- `cli/src/lib/windowSurfaces.ts`

Remove the GPL, LGPL and CC BY covers and their references.

- `desktop/assets/store/covers/LICENSE-blender-CC-BY-4.0`
- `desktop/assets/store/covers/LICENSE-bonsai-mcp`
- `desktop/assets/store/covers/LICENSE-freecad-LGPL-2.1`
- `desktop/assets/store/covers/LICENSE-kicad-CC-BY-3.0`
- `desktop/assets/store/covers/LICENSE-openscad`
- `desktop/assets/store/covers/blender.jpg`
- `desktop/assets/store/covers/bonsai-mcp.jpg`
- `desktop/assets/store/covers/freecad.png`
- `desktop/assets/store/covers/kicad.jpg`
- `desktop/assets/store/covers/openscad.png`

Remove product report forwarding, preferences and their transport fixtures. Keep independent UI tests on local callbacks.

- `desktop/lib/measurement/task_feedback.dart`
- `desktop/lib/shared/widgets/product_feedback.dart`
- `desktop/test/measurement_controls_test.dart`
- `desktop/test/privacy_section_test.dart`
- `desktop/test/product_delivery_test.dart`
- `desktop/test/product_feedback_test.dart`
- `desktop/test/product_health_test.dart`
- `desktop/test/product_measurement_test.dart`
- `desktop/test/setup_measurement_transport_test.dart`
- `desktop/test/setup_preference_store_test.dart`
- `desktop/test/setup_privacy_flow_test.dart`
- `desktop/test/setup_step_measurement_test.dart`
- `mobile/lib/measurement/task_feedback.dart`
- `mobile/lib/phone/privacy_page.dart`
- `mobile/lib/phone/privacy_shared_fields.dart`
- `mobile/lib/shared/widgets/product_feedback.dart`
- `mobile/test/app_state_flow_measurement_test.dart`
- `mobile/test/launch_measurement_test.dart`
- `mobile/test/measurement_controls_test.dart`
- `mobile/test/onboarding_measurement_test.dart`
- `mobile/test/privacy_page_test.dart`
- `mobile/test/product_connections_test.dart`
- `mobile/test/product_feedback_test.dart`
- `mobile/test/product_measurement_test.dart`
- `mobile/test/product_resumes_test.dart`

GPL

- `store/agents/blender/.gitignore`
- `store/agents/blender/AGENTS.md`
- `store/agents/blender/BPY_VERSION`
- `store/agents/blender/BPY_VERSION_INTEL_MAC`
- `store/agents/blender/LICENSE`
- `store/agents/blender/LICENSE-blender`
- `store/agents/blender/README.md`
- `store/agents/blender/harness.json`
- `store/agents/blender/skills/blender/SKILL.md`
- `store/agents/blender/store.json`
- `store/agents/blender/template/.gitignore`
- `store/agents/blender/template/scenes/hello.py`
- `store/agents/blender/toolchain/LICENSE`
- `store/agents/blender/toolchain/doctor.sh`
- `store/agents/blender/toolchain/harness_blender.py`
- `store/agents/blender/toolchain/harness_design.py`
- `store/agents/blender/toolchain/init-workspace.sh`
- `store/agents/blender/toolchain/runtimes.sh`
- `store/agents/blender/toolchain/setup.sh`
- `store/agents/blender/toolchain/test_harness_blender.py`
- `store/agents/blender/toolchain/test_harness_design.py`
- `store/agents/blender/toolchain/test_scripts.py`
- `store/agents/blender/toolchain/test_verdict.py`
- `store/agents/blender/toolchain/verdict.py`

GPL-2.0

- `store/agents/circuitjs/.gitignore`
- `store/agents/circuitjs/AGENTS.md`
- `store/agents/circuitjs/LICENSE`
- `store/agents/circuitjs/LICENSE-circuitjs1`
- `store/agents/circuitjs/README.md`
- `store/agents/circuitjs/THIRD_PARTY_NOTICES.md`
- `store/agents/circuitjs/VERSIONS`
- `store/agents/circuitjs/harness.json`
- `store/agents/circuitjs/lab/capture.mjs`
- `store/agents/circuitjs/lab/plots.mjs`
- `store/agents/circuitjs/lab/store.mjs`
- `store/agents/circuitjs/lab/ui.css`
- `store/agents/circuitjs/lab/ui.mjs`
- `store/agents/circuitjs/lab/zip.mjs`
- `store/agents/circuitjs/skills/circuitjs/SKILL.md`
- `store/agents/circuitjs/skills/circuitjs/examples/555square.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/README.md`
- `store/agents/circuitjs/skills/circuitjs/examples/amp-invert.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/amp-noninvert.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/filt-lopass.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/ledflasher.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/lrc.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/npn.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/rectify.txt`
- `store/agents/circuitjs/skills/circuitjs/examples/voltdivide.txt`
- `store/agents/circuitjs/store.json`
- `store/agents/circuitjs/template/README.md`
- `store/agents/circuitjs/template/circuit.txt`
- `store/agents/circuitjs/test/fixtures/rc-scope-lab.txt`
- `store/agents/circuitjs/test/preload.mjs`
- `store/agents/circuitjs/test/scope-lab-browser.mjs`
- `store/agents/circuitjs/test/scope-lab.test.mjs`
- `store/agents/circuitjs/test/viewer.test.mjs`
- `store/agents/circuitjs/toolchain/doctor.sh`
- `store/agents/circuitjs/toolchain/init-workspace.sh`
- `store/agents/circuitjs/toolchain/runtimes.sh`
- `store/agents/circuitjs/toolchain/setup.sh`
- `store/agents/circuitjs/toolchain/test_scripts.py`
- `store/agents/circuitjs/toolchain/test_verdict.py`
- `store/agents/circuitjs/toolchain/verdict.py`
- `store/agents/circuitjs/viewer.html`
- `store/agents/circuitjs/viewer.mjs`
- `store/agents/circuitjs/viewer.sh`

Remove the AGPL upstream source pin and fetcher. Keep the MIT wrapper.

- `store/agents/comfy-mcp/LICENSE-upstream`
- `store/agents/comfy-mcp/toolchain/studio_fetch.py`
- `store/agents/comfy-mcp/upstream.lock.json`

AGPL-3.0

- `store/agents/openmontage/.gitignore`
- `store/agents/openmontage/AGENTS.md`
- `store/agents/openmontage/LICENSE`
- `store/agents/openmontage/README.md`
- `store/agents/openmontage/TESTING.md`
- `store/agents/openmontage/THIRD_PARTY_NOTICES.md`
- `store/agents/openmontage/VERSIONS`
- `store/agents/openmontage/harness.json`
- `store/agents/openmontage/package-lock.json`
- `store/agents/openmontage/package.json`
- `store/agents/openmontage/requirements.in`
- `store/agents/openmontage/requirements.lock`
- `store/agents/openmontage/screenshots/review.png`
- `store/agents/openmontage/screenshots/studio.png`
- `store/agents/openmontage/store.json`
- `store/agents/openmontage/template/.gitignore`
- `store/agents/openmontage/template/projects/afterglow/artifacts/asset_manifest.json`
- `store/agents/openmontage/template/projects/afterglow/artifacts/edit_decisions.json`
- `store/agents/openmontage/template/projects/afterglow/artifacts/render_report.json`
- `store/agents/openmontage/template/projects/afterglow/artifacts/scene_plan.json`
- `store/agents/openmontage/template/projects/afterglow/artifacts/script.json`
- `store/agents/openmontage/template/projects/afterglow/composition/index.tsx`
- `store/agents/openmontage/template/projects/afterglow/composition/props.json`
- `store/agents/openmontage/template/projects/afterglow/renders/afterglow.mp4`
- `store/agents/openmontage/template/projects/afterglow/snapshots/01.jpg`
- `store/agents/openmontage/template/projects/afterglow/snapshots/02.jpg`
- `store/agents/openmontage/template/projects/afterglow/snapshots/03.jpg`
- `store/agents/openmontage/template/projects/afterglow/snapshots/04.jpg`
- `store/agents/openmontage/test/studio.e2e.mjs`
- `store/agents/openmontage/toolchain/doctor.sh`
- `store/agents/openmontage/toolchain/env.sh`
- `store/agents/openmontage/toolchain/init-workspace.sh`
- `store/agents/openmontage/toolchain/init_workspace.py`
- `store/agents/openmontage/toolchain/montage`
- `store/agents/openmontage/toolchain/render.py`
- `store/agents/openmontage/toolchain/runtimes.sh`
- `store/agents/openmontage/toolchain/setup.sh`
- `store/viewers/film-viewer/.gitignore`
- `store/viewers/film-viewer/LICENSE`
- `store/viewers/film-viewer/README.md`
- `store/viewers/film-viewer/VERSIONS`
- `store/viewers/film-viewer/doctor.sh`
- `store/viewers/film-viewer/harness.json`
- `store/viewers/film-viewer/requirements.in`
- `store/viewers/film-viewer/requirements.lock`
- `store/viewers/film-viewer/runtimes.sh`
- `store/viewers/film-viewer/server.py`
- `store/viewers/film-viewer/setup.sh`
- `store/viewers/film-viewer/store.json`
- `store/viewers/film-viewer/ui/index.html`
- `store/viewers/film-viewer/ui/studio.css`
- `store/viewers/film-viewer/ui/studio.js`
- `store/viewers/film-viewer/viewer.sh`

Remove the EPL-2.0 SUMO wheel, source pin and build. Keep SimSkill.

- `store/agents/simskill/LICENSE-sumo`
- `store/agents/simskill/NOTICE-sumo.md`
- `store/agents/simskill/requirements.in`
- `store/agents/simskill/requirements.lock`
- `store/agents/simskill/toolchain/build-sumo.sh`

Remove the AGPL REPL dependency and its installer. Keep the MIT wrapper.

- `store/agents/strudel/LICENSE-strudel`

Remove the GPL Icarus Verilog download. Only use tools already installed.

- `store/agents/yosys/LICENSE-iverilog`

Remove the TUI measurement queue, event collection and delivery to the daemon.

- `tui/src/measure.rs`

Company website and distribution pages.

- `website/.dockerignore`
- `website/.gitignore`
- `website/Dockerfile.k8s`
- `website/README.md`
- `website/docker-entrypoint.sh`
- `website/eslint.config.mjs`
- `website/harness-web-release.json`
- `website/next.config.js`
- `website/package-lock.json`
- `website/package.json`
- `website/public/.well-known/mcp-registry-auth`
- `website/public/agents/index.html`
- `website/public/device/apps/chatgpt.png`
- `website/public/device/apps/claude.png`
- `website/public/device/apps/cursor.png`
- `website/public/device/apps/herdr.png`
- `website/public/device/apps/orca.png`
- `website/public/device/apps/terminal.png`
- `website/public/device/apps/vscode.png`
- `website/public/device/dial-dark.png`
- `website/public/device/dial.png`
- `website/public/device/face.webp`
- `website/public/device/icon.png`
- `website/public/device/menubar.svg`
- `website/public/icon.svg`
- `website/public/llms.txt`
- `website/public/open-harnesses/alpine-drift/.gitignore`
- `website/public/open-harnesses/alpine-drift/cover.png`
- `website/public/open-harnesses/alpine-drift/index.html`
- `website/public/open-harnesses/alpine-drift/package.json`
- `website/public/open-harnesses/alpine-drift/preview.html`
- `website/public/open-harnesses/alpine-drift/recording.mp4`
- `website/public/open-harnesses/alpine-drift/source-files.json`
- `website/public/open-harnesses/alpine-drift/src/main.ts`
- `website/public/open-harnesses/alpine-drift/src/style.css`
- `website/public/open-harnesses/alpine-drift/studio.json`
- `website/public/open-harnesses/alpine-drift/tsconfig.json`
- `website/public/open-harnesses/blue-hour/cover.svg`
- `website/public/open-harnesses/blue-hour/index.html`
- `website/public/open-harnesses/field-notes/cover.svg`
- `website/public/open-harnesses/field-notes/index.html`
- `website/public/open-harnesses/harness-keynote/assets/chart.svg`
- `website/public/open-harnesses/harness-keynote/assets/hero.svg`
- `website/public/open-harnesses/harness-keynote/assets/reveal.svg`
- `website/public/open-harnesses/harness-keynote/cover.svg`
- `website/public/open-harnesses/harness-keynote/deck.md`
- `website/public/open-harnesses/harness-keynote/index.html`
- `website/public/open-harnesses/harness-keynote/source-files.json`
- `website/public/open-harnesses/lantern-room/cover.png`
- `website/public/open-harnesses/lantern-room/preview.html`
- `website/public/open-harnesses/lantern-room/recording.mp4`
- `website/public/open-harnesses/lantern-room/source-files.json`
- `website/public/open-harnesses/lantern-room/track.strudel`
- `website/public/open-harnesses/make-space/cover.svg`
- `website/public/open-harnesses/make-space/index.html`
- `website/public/open-harnesses/molecular-shapes/cover.png`
- `website/public/open-harnesses/molecular-shapes/molecules/hello.py`
- `website/public/open-harnesses/molecular-shapes/out/butane.conformers.sdf`
- `website/public/open-harnesses/molecular-shapes/out/butane.molecule.json`
- `website/public/open-harnesses/molecular-shapes/out/butane.png`
- `website/public/open-harnesses/molecular-shapes/out/butane.sdf`
- `website/public/open-harnesses/molecular-shapes/out/butane.svg`
- `website/public/open-harnesses/molecular-shapes/out/phenethyl-acetate.conformers.sdf`
- `website/public/open-harnesses/molecular-shapes/out/phenethyl-acetate.molecule.json`
- `website/public/open-harnesses/molecular-shapes/out/phenethyl-acetate.png`
- `website/public/open-harnesses/molecular-shapes/out/phenethyl-acetate.sdf`
- `website/public/open-harnesses/molecular-shapes/out/phenethyl-acetate.svg`
- `website/public/open-harnesses/molecular-shapes/out/properties.json`
- `website/public/open-harnesses/molecular-shapes/out/report.json`
- `website/public/open-harnesses/molecular-shapes/out/series.json`
- `website/public/open-harnesses/molecular-shapes/preview.html`
- `website/public/open-harnesses/molecular-shapes/recording.mp4`
- `website/public/open-harnesses/molecular-shapes/source-files.json`
- `website/public/open-harnesses/moonlight/cover.svg`
- `website/public/open-harnesses/moonlight/index.html`
- `website/public/open-harnesses/orbit/cover.svg`
- `website/public/open-harnesses/orbit/index.html`
- `website/public/open-harnesses/pleat/cover.svg`
- `website/public/open-harnesses/pleat/index.html`
- `website/public/open-harnesses/pocket-film/cover.svg`
- `website/public/open-harnesses/pocket-film/index.html`
- `website/public/open-harnesses/portable-light/cover.png`
- `website/public/open-harnesses/portable-light/main.typ`
- `website/public/open-harnesses/portable-light/out/main.pdf`
- `website/public/open-harnesses/portable-light/preview.html`
- `website/public/open-harnesses/portable-light/recording.mp4`
- `website/public/open-harnesses/portable-light/source-files.json`
- `website/public/open-harnesses/ribbon-lamp/assets/finishes.json`
- `website/public/open-harnesses/ribbon-lamp/blender-design.json`
- `website/public/open-harnesses/ribbon-lamp/cover.png`
- `website/public/open-harnesses/ribbon-lamp/out/model.glb`
- `website/public/open-harnesses/ribbon-lamp/out/report.json`
- `website/public/open-harnesses/ribbon-lamp/preview.html`
- `website/public/open-harnesses/ribbon-lamp/recording.mp4`
- `website/public/open-harnesses/ribbon-lamp/scenes/hello.py`
- `website/public/open-harnesses/ribbon-lamp/source-files.json`
- `website/public/open-harnesses/sales-story/cover.svg`
- `website/public/open-harnesses/sales-story/index.html`
- `website/public/open-harnesses/signal-study/circuit.txt`
- `website/public/open-harnesses/signal-study/cover.png`
- `website/public/open-harnesses/signal-study/preview.html`
- `website/public/open-harnesses/signal-study/recording.mp4`
- `website/public/open-harnesses/signal-study/source-files.json`
- `website/public/open-harnesses/sunday/cover.svg`
- `website/public/open-harnesses/sunday/index.html`
- `website/public/open-harnesses/two-futures/cover.png`
- `website/public/open-harnesses/two-futures/out/rollout.json`
- `website/public/open-harnesses/two-futures/out/rollout.model.xml`
- `website/public/open-harnesses/two-futures/out/rollout.qpos.json`
- `website/public/open-harnesses/two-futures/preview.html`
- `website/public/open-harnesses/two-futures/recording.mp4`
- `website/public/open-harnesses/two-futures/sim/go2_bob.py`
- `website/public/open-harnesses/two-futures/sim/go2_model.py`
- `website/public/open-harnesses/two-futures/sim/go2_stand.py`
- `website/public/open-harnesses/two-futures/sim/hello.py`
- `website/public/open-harnesses/two-futures/source-files.json`
- `website/public/os/README.md`
- `website/public/os/assets/OFL.txt`
- `website/public/os/assets/geist-mono.woff`
- `website/public/os/assets/geist-regular.woff`
- `website/public/os/assets/geist-semibold.woff`
- `website/public/os/assets/hn.png`
- `website/public/os/assets/install.png`
- `website/public/os/assets/mark.svg`
- `website/public/os/assets/signal-run.png`
- `website/public/os/assets/unlock.png`
- `website/public/os/assets/workspace.png`
- `website/public/os/demo.js`
- `website/public/os/index.html`
- `website/public/os/style.css`
- `website/public/robots.txt`
- `website/public/sitemap.xml`
- `website/scripts/agents-site.spec.ts`
- `website/scripts/check-agents-site.mjs`
- `website/scripts/check-harness-web.mjs`
- `website/scripts/check-os-site.mjs`
- `website/scripts/desktop-install.sh`
- `website/scripts/desktop-install.spec.ts`
- `website/scripts/desktop-redirect.spec.ts`
- `website/scripts/device-install.sh`
- `website/scripts/device-install.spec.ts`
- `website/scripts/fetch-harness-web.mjs`
- `website/scripts/generate-community-covers.py`
- `website/scripts/harness-web-assets.mjs`
- `website/scripts/harness-web-assets.test.mjs`
- `website/scripts/home-redirect.spec.ts`
- `website/scripts/ios-viewport-pin.test.mjs`
- `website/scripts/listings.spec.ts`
- `website/scripts/move-directory.mjs`
- `website/scripts/move-directory.test.mjs`
- `website/scripts/precompress.mjs`
- `website/scripts/precompress.test.mjs`
- `website/scripts/schemas/mcp-registry-server-2025-12-11.schema.json`
- `website/scripts/schemas/mcpb-manifest-0.3.schema.json`
- `website/scripts/upload-desktop-install-sh.sh`
- `website/src/app/api/community/[...path]/route.spec.ts`
- `website/src/app/api/community/[...path]/route.ts`
- `website/src/app/api/hub-usage/route.spec.ts`
- `website/src/app/api/hub-usage/route.ts`
- `website/src/app/app/QrCode.tsx`
- `website/src/app/app/StoreBadges.tsx`
- `website/src/app/app/page.module.css`
- `website/src/app/app/page.spec.tsx`
- `website/src/app/app/page.tsx`
- `website/src/app/desktop/download-macos/route.spec.ts`
- `website/src/app/desktop/download-macos/route.ts`
- `website/src/app/desktop/download/linux-arm64/route.spec.ts`
- `website/src/app/desktop/download/linux-arm64/route.ts`
- `website/src/app/desktop/download/linux-x64/route.spec.ts`
- `website/src/app/desktop/download/linux-x64/route.ts`
- `website/src/app/desktop/download/macos-arm64/route.ts`
- `website/src/app/desktop/download/windows/route.spec.ts`
- `website/src/app/desktop/download/windows/route.ts`
- `website/src/app/device/DeviceDownload.spec.tsx`
- `website/src/app/device/DeviceDownload.tsx`
- `website/src/app/device/DeviceFiles.tsx`
- `website/src/app/device/download-linux/route.spec.ts`
- `website/src/app/device/download-linux/route.ts`
- `website/src/app/device/download-macos/route.spec.ts`
- `website/src/app/device/download-macos/route.ts`
- `website/src/app/device/download-windows/route.spec.ts`
- `website/src/app/device/download-windows/route.ts`
- `website/src/app/device/page.module.css`
- `website/src/app/device/page.spec.tsx`
- `website/src/app/device/page.tsx`
- `website/src/app/download/page.module.css`
- `website/src/app/download/page.spec.tsx`
- `website/src/app/download/page.tsx`
- `website/src/app/favicon.ico`
- `website/src/app/flash-circle.ps1/flash-circle-ps1.spec.ts`
- `website/src/app/flash-circle.ps1/flash-circle.ps1`
- `website/src/app/flash-circle.ps1/route.ts`
- `website/src/app/flash-circle.sh/flash-circle.sh`
- `website/src/app/flash-circle.sh/flash-circle.spec.ts`
- `website/src/app/flash-circle.sh/route.ts`
- `website/src/app/globals.css`
- `website/src/app/hub/[id]/download/route.ts`
- `website/src/app/hub/[id]/fork/page.tsx`
- `website/src/app/hub/[id]/page.tsx`
- `website/src/app/hub/[id]/snapshot/route.ts`
- `website/src/app/hub/community.module.css`
- `website/src/app/hub/components/Comments.tsx`
- `website/src/app/hub/components/CreatorHead.tsx`
- `website/src/app/hub/components/CreatorPage.tsx`
- `website/src/app/hub/components/Detail.tsx`
- `website/src/app/hub/components/DetailHead.tsx`
- `website/src/app/hub/components/DetailNotice.tsx`
- `website/src/app/hub/components/ExploreIntro.tsx`
- `website/src/app/hub/components/Feed.tsx`
- `website/src/app/hub/components/FeedCard.tsx`
- `website/src/app/hub/components/FeedFilters.tsx`
- `website/src/app/hub/components/FeedToast.tsx`
- `website/src/app/hub/components/ForkButton.tsx`
- `website/src/app/hub/components/ForkedFrom.tsx`
- `website/src/app/hub/components/Forks.tsx`
- `website/src/app/hub/components/HarnessFiles.tsx`
- `website/src/app/hub/components/HarnessTags.tsx`
- `website/src/app/hub/components/Header.tsx`
- `website/src/app/hub/components/HubFooter.tsx`
- `website/src/app/hub/components/HubView.tsx`
- `website/src/app/hub/components/ReportForm.tsx`
- `website/src/app/hub/components/SearchField.tsx`
- `website/src/app/hub/components/ShareMenu.tsx`
- `website/src/app/hub/components/SidePanel.tsx`
- `website/src/app/hub/components/SocialIcons.tsx`
- `website/src/app/hub/components/SourceFileDetails.tsx`
- `website/src/app/hub/components/Transcript.tsx`
- `website/src/app/hub/components/Unavailable.tsx`
- `website/src/app/hub/components/Viewer.tsx`
- `website/src/app/hub/components/community.spec.tsx`
- `website/src/app/hub/components/explore.module.css`
- `website/src/app/hub/components/footer.module.css`
- `website/src/app/hub/components/share.module.css`
- `website/src/app/hub/components/toast.module.css`
- `website/src/app/hub/components/useCanonicalAddress.ts`
- `website/src/app/hub/components/useCreator.ts`
- `website/src/app/hub/components/useDismiss.ts`
- `website/src/app/hub/components/useFeed.ts`
- `website/src/app/hub/components/useFeedView.ts`
- `website/src/app/hub/components/useHarnessDetail.ts`
- `website/src/app/hub/components/useHarnessFiles.ts`
- `website/src/app/hub/components/useHubView.ts`
- `website/src/app/hub/components/useMenuKeys.ts`
- `website/src/app/hub/components/useRefreshOnReturn.ts`
- `website/src/app/hub/components/useScrollRow.ts`
- `website/src/app/hub/components/useSignedIn.ts`
- `website/src/app/hub/components/useUnread.ts`
- `website/src/app/hub/creators/[id]/page.tsx`
- `website/src/app/hub/following/layout.tsx`
- `website/src/app/hub/following/page.tsx`
- `website/src/app/hub/import/route.spec.ts`
- `website/src/app/hub/import/route.ts`
- `website/src/app/hub/layout.tsx`
- `website/src/app/hub/notifications/NotificationRow.tsx`
- `website/src/app/hub/notifications/layout.tsx`
- `website/src/app/hub/notifications/notifications.module.css`
- `website/src/app/hub/notifications/page.tsx`
- `website/src/app/hub/notifications/useNotifications.ts`
- `website/src/app/hub/page.tsx`
- `website/src/app/hub/privatePage.ts`
- `website/src/app/hub/publish/components/ConversationEditor.tsx`
- `website/src/app/hub/publish/components/DetailsFields.tsx`
- `website/src/app/hub/publish/components/EnglishNotice.tsx`
- `website/src/app/hub/publish/components/FilesReview.spec.tsx`
- `website/src/app/hub/publish/components/FilesReview.tsx`
- `website/src/app/hub/publish/components/ProjectInputs.tsx`
- `website/src/app/hub/publish/components/PublishChecks.tsx`
- `website/src/app/hub/publish/components/PublishTarget.tsx`
- `website/src/app/hub/publish/components/UnpublishAction.tsx`
- `website/src/app/hub/publish/layout.tsx`
- `website/src/app/hub/publish/page.spec.tsx`
- `website/src/app/hub/publish/page.tsx`
- `website/src/app/hub/publish/projectFiles.ts`
- `website/src/app/hub/publish/publication.ts`
- `website/src/app/hub/publish/useEnglishDraft.ts`
- `website/src/app/hub/publish/usePublishDraft.ts`
- `website/src/app/hub/reports/layout.tsx`
- `website/src/app/hub/reports/page.tsx`
- `website/src/app/hub/reports/useReviewQueue.ts`
- `website/src/app/hub/sitemap.ts`
- `website/src/app/hub/yours/layout.tsx`
- `website/src/app/hub/yours/page.tsx`
- `website/src/app/layout.tsx`
- `website/src/app/os/latest/route.spec.ts`
- `website/src/app/os/latest/route.ts`
- `website/src/app/pair/page.module.css`
- `website/src/app/pair/page.spec.tsx`
- `website/src/app/pair/page.tsx`
- `website/src/fonts/geist/Geist-latin.woff2`
- `website/src/fonts/geist/GeistMono-latin.woff2`
- `website/src/fonts/geist/OFL.txt`
- `website/src/fonts/geist/SOURCE`
- `website/src/fonts/noRemoteFonts.spec.ts`
- `website/src/lib/community/bundle.ts`
- `website/src/lib/community/client.spec.ts`
- `website/src/lib/community/client.ts`
- `website/src/lib/community/comments.spec.ts`
- `website/src/lib/community/comments.ts`
- `website/src/lib/community/community.spec.ts`
- `website/src/lib/community/contract.spec.ts`
- `website/src/lib/community/contract.ts`
- `website/src/lib/community/drafts.ts`
- `website/src/lib/community/featured.json`
- `website/src/lib/community/feed.spec.ts`
- `website/src/lib/community/feed.ts`
- `website/src/lib/community/files.ts`
- `website/src/lib/community/gzip.ts`
- `website/src/lib/community/handoff.spec.ts`
- `website/src/lib/community/handoff.ts`
- `website/src/lib/community/hubMeasure.spec.ts`
- `website/src/lib/community/hubMeasure.ts`
- `website/src/lib/community/hubMetrics.spec.ts`
- `website/src/lib/community/hubMetrics.ts`
- `website/src/lib/community/notifications.ts`
- `website/src/lib/community/outputCheck.spec.ts`
- `website/src/lib/community/outputCheck.ts`
- `website/src/lib/community/preview.ts`
- `website/src/lib/community/reports.ts`
- `website/src/lib/community/secrets.spec.ts`
- `website/src/lib/community/secrets.ts`
- `website/src/lib/community/server.ts`
- `website/src/lib/community/session.spec.ts`
- `website/src/lib/community/session.ts`
- `website/src/lib/community/share.spec.ts`
- `website/src/lib/community/share.ts`
- `website/src/lib/community/slug.spec.ts`
- `website/src/lib/community/slug.ts`
- `website/src/lib/community/social.ts`
- `website/src/lib/community/starters.ts`
- `website/src/lib/community/time.spec.ts`
- `website/src/lib/community/time.ts`
- `website/src/lib/community/translation.ts`
- `website/src/lib/community/types.ts`
- `website/src/lib/desktopManifest.ts`
- `website/src/lib/desktopPlatform.spec.ts`
- `website/src/lib/desktopPlatform.ts`
- `website/src/lib/deviceArch.spec.ts`
- `website/src/lib/deviceArch.ts`
- `website/src/lib/deviceRelease.spec.ts`
- `website/src/lib/deviceRelease.ts`
- `website/src/lib/installCommand.spec.ts`
- `website/src/lib/installCommand.ts`
- `website/src/lib/osRelease.spec.ts`
- `website/src/lib/osRelease.ts`
- `website/src/lib/phoneApp.spec.ts`
- `website/src/lib/phoneApp.ts`
- `website/src/lib/signInAttribution.spec.ts`
- `website/src/lib/signInAttribution.ts`
- `website/src/lib/useVisitorPlatform.ts`
- `website/src/lib/webApp.ts`
- `website/src/proxy.spec.ts`
- `website/src/proxy.ts`
- `website/src/test/setup.ts`
- `website/src/types/jest-dom.d.ts`
- `website/tsconfig.json`
- `website/vitest.config.ts`


## Edited upstream files

Retire company endpoints and download targets. Use reserved addresses for examples and test fixtures.

- `.claude-plugin/marketplace.json`
- `.github/assets/coding/README.md`
- `.github/workflows/ci.yml`
- `.github/workflows/desktop-internal-build.yml`
- `.github/workflows/release-desktop.yml`
- `.github/workflows/release-grid-runtime.yml`
- `.github/workflows/release-node-runtime-windows.yml`
- `.github/workflows/release-tmux-runtime.yml`
- `.github/workflows/release-web.yml`
- `.github/workflows/release.yml`
- `.github/workflows/website-checks.yml`
- `.github/workflows/windows-desktop.yml`
- `Makefile`
- `README.md`
- `SECURITY.md`
- `cli/README.md`
- `cli/RELEASE.md`
- `cli/docker/harness-mcp/Dockerfile`
- `cli/e2e/fleet.e2e.ts`
- `cli/e2e/migration.e2e.ts`
- `cli/e2e/relay.e2e.ts`
- `cli/packages/harness-mcp/README.md`
- `cli/packages/harness-mcp/mcpb/manifest.json`
- `cli/packages/harness-mcp/package.json`
- `cli/scripts/connector-assets.mjs`
- `cli/scripts/e2e/home-move-upgrade.sh`
- `cli/scripts/install-cli.sh`
- `cli/scripts/lib/build-label.sh`
- `cli/scripts/promote-pty-payload.sh`
- `cli/scripts/publish-cli-staging.sh`
- `cli/scripts/publish-node-runtime-windows.sh`
- `cli/scripts/publish-pty-payload.sh`
- `cli/scripts/release-cli.sh`
- `cli/scripts/upload-cli.sh`
- `cli/scripts/upload-install-ps1.sh`
- `cli/scripts/upload-install-sh.sh`
- `cli/scripts/windows-ci/check-pty-signatures.ps1`
- `cli/scripts/windows-cli-e2e/evidence/linux-install-2.log`
- `cli/scripts/windows-cli-e2e/evidence/linux-install.log`
- `cli/scripts/windows-cli-e2e/evidence/mac-install-2.log`
- `cli/scripts/windows-cli-e2e/evidence/mac-install.log`
- `cli/scripts/windows-cli-e2e/evidence/preflight.log`
- `cli/scripts/windows-cli-e2e/evidence/rf4-reinstall.log`
- `cli/scripts/windows-cli-e2e/evidence/s1-install.log`
- `cli/scripts/windows-cli-e2e/evidence/s3-cdn.log`
- `cli/scripts/windows-cli-e2e/evidence/s5-login.log`
- `cli/scripts/windows-cli-e2e/evidence/s7-half.log`
- `cli/scripts/windows-cli-e2e/fake-cdn.mjs`
- `cli/scripts/windows-cli-e2e/fake-cdn.sh`
- `cli/scripts/windows-cli-e2e/vm-cdn.ps1`
- `cli/src/agentClient/help.ts`
- `cli/src/e2e/e2e.spec.ts`
- `cli/src/e2e/paneProbe.ts`
- `cli/src/engines/__fixtures__/other-runtime.golden.json`
- `cli/src/engines/grok/runtimeProfile.spec.ts`
- `cli/src/engines/grok/runtimeProfile.ts`
- `cli/src/engines/opencode/tuiFlags.spec.ts`
- `cli/src/lib/__fixtures__/fakeGrid.ts`
- `cli/src/lib/agentFrame.spec.ts`
- `cli/src/lib/engineLaunch.spec.ts`
- `cli/src/lib/gridAssignment.spec.ts`
- `cli/src/lib/gridAttach.spec.ts`
- `cli/src/lib/gridDerive.spec.ts`
- `cli/src/lib/gridEnsure.spec.ts`
- `cli/src/lib/gridInstall.ts`
- `cli/src/lib/gridTarget.spec.ts`
- `cli/src/lib/gridWebMcp.ts`
- `cli/src/lib/launchOverrides.spec.ts`
- `cli/src/lib/newCommand.ts`
- `cli/src/lib/runtimeProfileController.spec.ts`
- `cli/src/scripts/promotePtyPayload.spec.ts`
- `cli/src/scripts/publishCliStaging.spec.ts`
- `cli/src/scripts/publishDesktopWindowsStaging.spec.ts`
- `cli/src/scripts/publishNodeRuntimeWindows.spec.ts`
- `cli/src/scripts/publishPtyPayload.spec.ts`
- `cli/src/scripts/uploadDesktopWindows.spec.ts`
- `cli/src/scripts/windowsWorkflows.spec.ts`
- `cli/src/testing/backendListeningPort.spec.ts`
- `desktop/README.md`
- `desktop/RELEASE.md`
- `desktop/assets/connector-icons/NOTICE.txt`
- `desktop/assets/devices/README.md`
- `desktop/design/desktop-ui-migration.md`
- `desktop/design/environment-setup-prototype.html`
- `desktop/design/provider-settings-prototypes.html`
- `desktop/design/rail-provider-pill.html`
- `desktop/design/web-ux-audit/README.md`
- `desktop/integration_test/device_app_install_native_test.dart`
- `desktop/integration_test/device_app_install_windows_linux_native_test.dart`
- `desktop/lib/auth/phone_sign_in.dart`
- `desktop/lib/core/desktop_build.dart`
- `desktop/lib/core/phone_app_links.dart`
- `desktop/lib/devices/device_app_manifest.dart`
- `desktop/lib/devices/devices_screen.dart`
- `desktop/lib/sharing/share_harness_dialog.dart`
- `desktop/lib/widgets/add_phone_dialog.dart`
- `desktop/lib/widgets/harness_start_page.dart`
- `desktop/lib/widgets/pane_menu.dart`
- `desktop/lib/widgets/web_download_button.dart`
- `desktop/macos/Runner/Configs/AppInfo.xcconfig`
- `desktop/scripts/build-macos-variants.py`
- `desktop/scripts/build-web-release.sh`
- `desktop/scripts/publish-desktop-windows-staging.sh`
- `desktop/scripts/publish-managed-grid-runtime.sh`
- `desktop/scripts/publish-managed-node-runtime.sh`
- `desktop/scripts/publish-managed-tmux-runtime.sh`
- `desktop/scripts/release-desktop.sh`
- `desktop/scripts/release-web.sh`
- `desktop/scripts/upload-desktop-linux.sh`
- `desktop/scripts/upload-desktop-windows.sh`
- `desktop/scripts/upload-desktop.sh`
- `desktop/scripts/verify-website-only-release.py`
- `desktop/scripts/windows-e2e/e2e_tools.py`
- `desktop/scripts/windows-e2e/test_e2e_tools.py`
- `desktop/test/add_phone_dialog_test.dart`
- `desktop/test/approval_sign_in_panel_test.dart`
- `desktop/test/cli_transcript_test.dart`
- `desktop/test/community_publish_test.dart`
- `desktop/test/daemon_tcp_port_test.dart`
- `desktop/test/desktop_build_test.dart`
- `desktop/test/devices/device_app_installer_test.dart`
- `desktop/test/devices/device_app_manifest_test.dart`
- `desktop/test/environment_provisioner_test.dart`
- `desktop/test/environment_provisioner_windows_test.dart`
- `desktop/test/grid_model_picker_test.dart`
- `desktop/test/harness_start_page_test.dart`
- `desktop/test/local_cli_discovery_test.dart`
- `desktop/test/login_screen_phone_test.dart`
- `desktop/test/machine_sharing_form_test.dart`
- `desktop/test/phone_sign_in_test.dart`
- `desktop/test/serial_port_lease_test.dart`
- `desktop/test/shared_agent_page_test.dart`
- `desktop/test/sign_in_step_flow_test.dart`
- `desktop/test/tauri_signature_test.dart`
- `desktop/test/trusted_pipe_test.dart`
- `desktop/test/web_release_script_test.dart`
- `desktop/tool/test_flavor.py`
- `desktop/tool/web_ux/scenarios/welcome.dart`
- `device-app/RELEASE.md`
- `device-app/scripts/device-manifest.py`
- `device-app/scripts/e2e/https-fake-cdn.py`
- `device-app/scripts/e2e/linux-install.sh`
- `device-app/scripts/e2e/linux.sh`
- `device-app/scripts/e2e/windows.ps1`
- `device-app/scripts/release-device.sh`
- `device-app/scripts/test_device_manifest.py`
- `device-app/scripts/test_e2e_linux.py`
- `device-app/scripts/test_release_device.py`
- `device-app/src-tauri/src/app.rs`
- `device-app/src-tauri/src/install.rs`
- `device-app/src-tauri/src/parity.rs`
- `device-app/src-tauri/src/types.rs`
- `device-app/src-tauri/tauri.conf.json`
- `device-app/ui/src/gallery.ts`
- `devices/harness-device/firmware/RELEASE.md`
- `devices/harness-device/firmware/scripts/upload-firmware.sh`
- `devices/harness-device/firmware/scripts/upload-flasher.sh`
- `devices/harness-pro/firmware/scripts/upload-firmware.sh`
- `docs/architecture.md`
- `docs/design/2026-10-03-harnessd.md`
- `docs/design/2026-10-11-agent-client.md`
- `docs/engines.md`
- `docs/hn-local-models.md`
- `docs/performance/2026-10-02-desktop-download-verification.json`
- `docs/performance/2026-10-02-single-macos-build.json`
- `docs/plans/2026-09-14-004-harness-grid-plan.md`
- `docs/plans/2026-09-15-006-harness-grid-websearch-e2e-plan.md`
- `docs/plans/2026-09-26-001-mobile-zero-questions.md`
- `docs/plans/2026-09-27-006-mobile-first-setup.md`
- `docs/plans/2026-09-27-007-share-links-and-comments.md`
- `docs/plans/2026-09-27-009-download-and-machine-startup.md`
- `docs/plans/2026-09-28-010-sharing-release.md`
- `docs/plans/2026-10-14-people-dau-retention.md`
- `docs/plans/2026-10-15-002-agent-next-steps-plan.md`
- `docs/plans/2026-11-02-harness-shares-list-index-plan.md`
- `docs/plans/2026-11-02-windows-bridge-pipe-plan.md`
- `docs/plans/2026-11-02-windows-native-peer-lookup-plan.md`
- `docs/plans/2026-11-03-dial-models-list-cap-plan.md`
- `docs/plans/2026-11-03-hub-reports-hide-plan.md`
- `docs/plans/2026-11-13-device-claude-orca-plan.md`
- `docs/plans/2026-11-13-device-menubar-design.md`
- `docs/plans/2026-11-13-device-menubar-plan.md`
- `docs/plans/2026-11-14-dial-pane-follow-plan.md`
- `docs/plans/2026-11-14-e2e-free-port-race-plan.md`
- `docs/plans/2026-11-14-e2e-harness-hygiene-design.md`
- `docs/plans/2026-11-14-e2e-harness-hygiene-plan.md`
- `docs/plans/2026-11-15-dial-claude-app-follow-plan.md`
- `docs/plans/2026-11-16-device-app-release-design.md`
- `docs/plans/2026-11-16-device-app-release-plan.md`
- `docs/plans/2026-11-16-orca-device-plugin-plan.md`
- `docs/plans/2026-11-17-desktop-installs-harness-device-design.md`
- `docs/plans/2026-11-17-desktop-installs-harness-device-plan.md`
- `docs/plans/2026-11-19-device-app-win-linux-plan.md`
- `docs/plans/2026-11-19-dial-voice-ten-minutes-timing.md`
- `docs/plans/2026-11-20-device-guide-page-design.md`
- `docs/plans/2026-11-20-device-guide-page-plan.md`
- `docs/plans/2026-11-21-ci-win-linux-e2e-plan.md`
- `docs/plans/2026-11-21-dial-app-eval-plan.md`
- `docs/plans/2026-11-21-linux-updates-verified-plan.md`
- `docs/plans/2026-11-23-device-app-shown-name-plan.md`
- `docs/plans/2026-11-23-dial-usage-counts-plan.md`
- `docs/plans/2026-11-25-web-arm64-download-meet-harness-note.md`
- `docs/plans/2026-11-27-windows-follower-ram-plan.md`
- `docs/plans/2026-12-02-voice-german-design.md`
- `docs/product-direction.md`
- `docs/product-measurement.md`
- `docs/research/2026-10-09-memory-architecture/research_notes/Harness memory architecture/harness_architecture.md`
- `docs/research/2026-10-11-listing-submissions.md`
- `docs/research/2026-10-11-where-to-list-harness.md`
- `docs/research/2026-10-14-mobile-app-tracking/index.html`
- `docs/research/2026-10-14-mobile-onboarding/index.html`
- `docs/research/2026-10-19-hub-tracking/index.html`
- `docs/research/2026-10-19-mcp-domain-auth-deploy.md`
- `docs/specs/2026-11-16-orca-device-plugin.md`
- `docs/superpowers/plans/2026-10-16-windows-native-cli.md`
- `docs/superpowers/plans/2026-10-18-windows-desktop.md`
- `docs/superpowers/plans/2026-10-19-windows-dial.md`
- `docs/superpowers/plans/2026-10-19-windows-installer.md`
- `docs/superpowers/plans/2026-11-10-node-24-runtime.md`
- `docs/superpowers/specs/2026-10-14-people-dau-retention-design.md`
- `docs/superpowers/specs/2026-10-16-hackathon-fo-samples-design.md`
- `docs/superpowers/specs/2026-10-16-windows-native-cli-design.md`
- `docs/superpowers/specs/2026-10-18-windows-desktop-design.md`
- `docs/superpowers/specs/2026-10-19-windows-installer-design.md`
- `docs/testing/windows-cli-e2e.md`
- `installer/build.rs`
- `installer/src/windows.rs`
- `mobile/RELEASE.md`
- `mobile/assets/connector-icons/NOTICE.txt`
- `mobile/lib/phone/privacy_policy.dart`
- `mobile/lib/phone/welcome/connect_code.dart`
- `mobile/lib/phone/welcome/onboarding_copy.dart`
- `mobile/lib/phone/welcome/scan_to_connect.dart`
- `mobile/lib/phone/welcome/your_computer.dart`
- `mobile/lib/viewer/direct_login.dart`
- `mobile/test/approve_sign_in_test.dart`
- `mobile/test/first_computer_flow_test.dart`
- `mobile/test/phone_edge/settings_behavior_test.dart`
- `mobile/test/phone_model_sheet_test.dart`
- `mobile/test/phone_welcome_first_screen_test.dart`
- `mobile/test/viewer/email_code_api_test.dart`
- `mobile/test/your_computer_test.dart`
- `os/live_update.py`
- `os/platforms/omarchy/README.md`
- `os/platforms/omarchy/install.sh`
- `os/platforms/omarchy/provision.sh`
- `os/setup.py`
- `os/tests/public_update_transport.py`
- `os/tests/update_pane_vm.py`
- `os/tests/vm.py`
- `plugins/harness-device-orca/README.md`
- `plugins/harness-device-orca/src/panel.test.tsx`
- `plugins/harness-device-orca/src/panel.tsx`
- `plugins/harness-device/.claude-plugin/plugin.json`
- `plugins/harness-device/.codex-plugin/plugin.json`
- `plugins/harness/.claude-plugin/plugin.json`
- `plugins/harness/.codex-plugin/plugin.json`
- `plugins/harness/.cursor-plugin/plugin.json`
- `plugins/harness/README.md`
- `plugins/harness/skills/harness/SKILL.md`
- `provider/README.md`
- `provider/spec/schema/event.json`
- `pty/src/command.rs`
- `samples/hackathon-fo/README.md`
- `scripts/desktop-release-candidate.py`
- `scripts/merge-validated-pr.py`
- `scripts/tests/test_desktop_release_candidate.py`
- `scripts/tests/test_desktop_signature.py`
- `scripts/tests/test_merge_validated_pr.py`
- `scripts/tests/test_website_only_release.py`
- `scripts/verify-desktop-release.py`
- `server.json`
- `store/agents/autonomous-grid/lib/fleet.mjs`
- `store/agents/autonomous-grid/test/connect.test.mjs`
- `store/agents/autonomous-grid/test/fleet.test.mjs`
- `store/agents/autonomous-grid/test/nowake.test.mjs`
- `store/agents/devices/AGENTS.md`
- `store/agents/devices/README.md`
- `store/agents/devices/store.json`
- `store/agents/machine-monitor/store.json`
- `store/agents/machine-monitor/toolchain/machines.mjs`
- `store/spec/schema/harness.schema.json`
- `store/spec/schema/verdict.schema.json`
- `tui/README.md`
- `tui/tests/fresh-user.py`
- `tui/tests/welcome-composer.py`
- `work/HUB-REVIEW-2026-10-07.md`

Apply the Mesh settings and check the offline default and relay log label.

- `cli/.env.example`

Keep JSON imports usable in the unbundled daemon. Copy the Codex provider asset and preserve its Node import attribute.

- `cli/build.mjs`

Remove the TUI account gate, handoff and sign-in continuations. Retire the end-to-end fixture requiring a company account.

- `cli/ci-e2e-durations.json`
- `tui/src/account.rs`
- `tui/src/commands.rs`
- `tui/src/input.rs`
- `tui/src/models.rs`
- `tui/src/os_welcome.rs`

Retire company endpoints and download targets. Use reserved addresses for examples and test fixtures. Use the installed CLI and local startup without an SSO command.

- `cli/packages/harness-mcp/index.mjs`

Require a local install or explicitly supplied metadata. Remove built-in download links.

- `cli/scripts/install.ps1`
- `cli/scripts/install.sh`
- `desktop/lib/bootstrap/environment_provisioner.dart`
- `installer/src/flow.rs`
- `installer/src/model.rs`

Use the installed CLI and local startup without an SSO command.

- `cli/src/agentClient/mcpPackage.spec.ts`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Remove obsolete account recovery instructions and the unused secret deletion module from the core dependency list. Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/architecture.coreFiles.txt`

Remove hosted routing and classifier workers. Preserve local name matching and exercise it with offline fixtures. Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Remove the force-update command, disable desktop checks, and keep missing daemon, runtime and TUI manifests offline. Installer tests supply their own fixtures. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes. Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/architecture.coreSpecs.txt`

Remove references to the retired manual updater in release content and failure logging checks.

- `cli/src/architecture.failureLogs.spec.ts`
- `cli/src/inboxEntry.spec.ts`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management.

- `cli/src/authCommand.spec.ts`
- `cli/src/cliSecretDelete.spec.ts`
- `cli/src/core/api.spec.ts`
- `cli/src/gridCommand.spec.ts`
- `cli/src/lib/authRefresh.ts`
- `cli/src/lib/authSession.spec.ts`
- `cli/src/lib/authSession.ts`
- `cli/src/lib/controlPlane.ts`
- `cli/src/lib/signOut.spec.ts`
- `cli/src/lib/trustFiles.ts`
- `cli/src/machinesCommand.spec.ts`
- `desktop/lib/auth/cli_login.dart`
- `desktop/lib/screens/login_screen.dart`
- `desktop/lib/viewer/direct_auth.dart`
- `desktop/lib/viewer/direct_auth_api.dart`
- `mobile/lib/main.dart`
- `mobile/lib/viewer/direct_auth.dart`
- `mobile/lib/viewer/direct_auth_api.dart`
- `mobile/lib/viewer/email_code_api.dart`

Remove product report forwarding, preferences and their transport fixtures. Keep independent UI tests on local callbacks.

- `cli/src/backendSocket.agentBrowser.spec.ts`
- `desktop/test/browser/browser_panel_test.dart`
- `desktop/test/first_arrival_test.dart`
- `desktop/test/layout_palette_test.dart`
- `desktop/test/remote_connect_measurement_test.dart`
- `desktop/test/settings_close_keys_test.dart`
- `desktop/test/shared_tabs_controller_test.dart`
- `desktop/test/sign_in_measurement_test.dart`
- `desktop/test/support/add_phone_measurement.dart`
- `desktop/test/support/hachi.dart`
- `desktop/test/windows_known_failures.txt`
- `mobile/test/first_message_any_session_test.dart`
- `mobile/test/focus_swipes_test.dart`
- `mobile/test/phone_edge/edge_fixture.dart`
- `mobile/test/viewer_app_fixture.dart`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Retire company endpoints and download targets. Use reserved addresses for examples and test fixtures. Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/backendSocket.spec.ts`

Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/backendSocket.ts`

Remove hosted routing and classifier workers. Preserve local name matching and exercise it with offline fixtures. Drop company payment and subscription refusals from machine selection. Keep vendor CLI usage and local account quotas separate. Supply loopback firmware fixtures after the device defaults are disabled.

- `cli/src/cable/cableHost.spec.ts`

Remove the dial and phone audio upload paths. Keep playback and local test transcribers. Check that recording needs neither a token nor a network request. Drop company payment and subscription refusals from machine selection. Keep vendor CLI usage and local account quotas separate. Preserve the local log callback when removing the dial upload.

- `cli/src/cable/cableHost.ts`

Remove hosted routing and classifier workers. Preserve local name matching and exercise it with offline fixtures.

- `cli/src/cable/cableSession.spec.ts`
- `cli/src/lib/voiceRouter.spec.ts`
- `cli/src/lib/voiceRouter.ts`
- `cli/src/services/devices.ts`
- `cli/src/services/router.spec.ts`
- `cli/src/services/router.ts`

Remove the dial and phone audio upload paths. Keep playback and local test transcribers. Check that recording needs neither a token nor a network request.

- `cli/src/cable/cableVoice.spec.ts`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Remove the force-update command, disable desktop checks, and keep missing daemon, runtime and TUI manifests offline. Installer tests supply their own fixtures. Retire company endpoints and download targets. Use reserved addresses for examples and test fixtures.

- `cli/src/cli.ts`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Remove the force-update command, disable desktop checks, and keep missing daemon, runtime and TUI manifests offline. Installer tests supply their own fixtures.

- `cli/src/cliCommand.spec.ts`
- `cli/src/cliStopFirst.spec.ts`

Apply the Mesh settings and check the offline default and relay log label. Check the offline defaults with an inherited Store mirror.

- `cli/src/config/env.spec.ts`

Apply the Mesh settings and check the offline default and relay log label. Remove the dial and phone audio upload paths. Keep playback and local test transcribers. Check that recording needs neither a token nor a network request.

- `cli/src/config/env.ts`

Remove hosted routing and classifier workers. Preserve local name matching and exercise it with offline fixtures. Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes. Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/core/api.ts`

Remove hosted routing and classifier workers. Preserve local name matching and exercise it with offline fixtures. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes.

- `cli/src/core/experimentQueries.spec.ts`

Reject remote share lookups and use file URLs in the local Git process fixtures. Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/core/gatewayLink.spec.ts`

Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes. Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/core/gatewayLink.ts`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes. Remove per-request measurement and the product counter channel between the core and gateway.

- `cli/src/core/main.ts`

Drop company payment and subscription refusals, and the dial's message for them, from machine selection. Keep vendor CLI usage and local account quotas separate.

- `cli/src/device/deviceFleet.ts`
- `desktop/lib/ws/ws_conn.dart`
- `mobile/lib/ws/ws_conn.dart`

Exercise the disabled update and device defaults. Staging tests use an explicit loopback manifest. Check the relay label without revealing the address.

- `cli/src/device/deviceLink.spec.ts`
- `cli/src/lib/flash.spec.ts`
- `cli/src/masterProcess.spec.ts`
- `cli/src/services/updaterProcess.spec.ts`

Remove obsolete account recovery instructions and the unused secret deletion module from the core dependency list.

- `cli/src/devicesCommand.spec.ts`

Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes.

- `cli/src/dsh/catalog.spec.ts`
- `cli/src/dsh/catalog.ts`
- `cli/src/dsh/install.spec.ts`
- `cli/src/dsh/install.ts`
- `cli/src/dsh/update.spec.ts`
- `cli/src/services/sharing.spec.ts`
- `cli/src/services/sharing.ts`
- `desktop/lib/community/fork_project.dart`
- `desktop/lib/community/hub_links.dart`
- `desktop/lib/community/publish_project.dart`

Reject remote share lookups and use file URLs in the local Git process fixtures.

- `cli/src/dsh/install.tied.spec.ts`
- `cli/src/dsh/installProcess.spec.ts`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes.

- `cli/src/gateway/accountRoutes.spec.ts`
- `cli/src/gateway/accountRoutes.ts`
- `cli/src/lib/stateWrites.guard.spec.ts`
- `desktop/lib/api/api_client.dart`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts.

- `cli/src/gateway/gateway.spec.ts`
- `desktop/lib/measurement/product_measurement.dart`
- `desktop/lib/settings/sections/experimental_section.dart`
- `desktop/lib/settings/sections/privacy_section.dart`
- `desktop/lib/shortcuts/keymap_commands.dart`
- `mobile/lib/app_shell.dart`
- `mobile/lib/measurement/product_measurement.dart`
- `mobile/lib/phone/settings_page.dart`
- `mobile/lib/state/app_state.dart`

Send no Hub counters from the browser build. The website that collected them is not shipped.

- `desktop/lib/measurement/hub_usage_browser_web.dart`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Remove window counts and presence reports while preserving the transport heartbeat.

- `cli/src/gateway/gateway.ts`

Remove product report forwarding, preferences and their transport fixtures. Keep independent UI tests on local callbacks. Remove per-request measurement and the product counter channel between the core and gateway. Remove window counts and presence reports while preserving the transport heartbeat.

- `cli/src/gateway/gatewayProcess.spec.ts`

Remove product report forwarding, preferences and their transport fixtures. Keep independent UI tests on local callbacks. Remove window counts and presence reports while preserving the transport heartbeat.

- `cli/src/gateway/gatewayProcess.ts`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes.

- `cli/src/gateway/start.ts`

Apply the Mesh settings and check the offline default and relay log label. Remove window counts and presence reports while preserving the transport heartbeat.

- `cli/src/gateway/upstream.spec.ts`

Remove window counts and presence reports while preserving the transport heartbeat.

- `cli/src/gateway/upstream.ts`

Load the destination guard before every Node client.

- `cli/src/lib/connectWait.ts`

Use the slug of the reserved fixture hostname.

- `cli/src/lib/gridLaunch.spec.ts`
- `cli/src/lib/gridLaunch.ts`

Use local catalog data for the model lifecycle tests. Remove the fake company account and catalog server.

- `cli/src/lib/localModels.integration.spec.ts`

Remove the hosted model catalog and its credential lookup. Tests use only in-memory catalog data.

- `cli/src/lib/localModels.spec.ts`
- `cli/src/lib/localModels.ts`

Remove the force-update command, disable desktop checks, and keep missing daemon, runtime and TUI manifests offline. Installer tests supply their own fixtures.

- `cli/src/lib/runtimeInstall.spec.ts`
- `cli/src/lib/runtimeInstall.ts`
- `cli/src/lib/selfUpdate.ts`
- `cli/src/lib/windows/runtimeInstall.win.spec.ts`
- `cli/src/tui/install.spec.ts`
- `cli/src/tui/install.ts`
- `cli/src/tui/update.integration.spec.ts`
- `desktop/lib/update/desktop_updater.dart`

Avoid probing public STUN servers or resolving their names.

- `cli/src/lib/stunSelect.ts`

Discard legacy observation frames before dispatch or relay.

- `cli/src/localWsServer.spec.ts`
- `cli/src/localWsServer.ts`

Retire the remote grant fixture with shared links.

- `cli/src/messages/sharedTabs.spec.ts`

Retire company endpoints and download targets. Use reserved addresses for examples and test fixtures. Check for empty default installer manifests and reserved staging fixtures.

- `cli/src/scripts/fakeCdn.spec.ts`
- `cli/src/scripts/install.spec.ts`
- `cli/src/scripts/installPs1.spec.ts`
- `cli/src/scripts/uploadInstallPs1.spec.ts`

Stop service processes sending product counters to the core.

- `cli/src/services/agentBrowserProcess.spec.ts`
- `cli/src/services/agentBrowserProcess.ts`
- `cli/src/services/agentCleanupProcess.spec.ts`
- `cli/src/services/goalsProcess.spec.ts`
- `cli/src/services/hachiProcess.spec.ts`
- `cli/src/services/messagesProcess.spec.ts`
- `cli/src/services/processCoreApi.spec.ts`
- `cli/src/services/processCoreApi.ts`

Remove hosted routing and classifier workers. Preserve local name matching and exercise it with offline fixtures. Remove the exit hook assertion for the deleted routing worker. Check that the disabled dial leaves no worker.

- `cli/src/services/devices.spec.ts`

Retire only the two comparisons with deleted backend copies. The remaining device vectors are checked separately.

- `cli/vitest.config.ts`

Remove the GPL, LGPL and CC BY covers and their references.

- `desktop/assets/store/README.md`
- `desktop/assets/store/covers/sources.json`
- `desktop/lib/store/store_cover_art.dart`

Remove server defaults from the desktop and phone clients.

- `desktop/lib/core/config.dart`
- `mobile/lib/core/config.dart`
- `mobile/lib/settings/config_store.dart`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes. Remove product report forwarding, preferences and their transport fixtures. Keep independent UI tests on local callbacks.

- `desktop/lib/screens/swarm_screen.dart`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Use the bundled Store index and local Git checkouts only. Remove the live catalog, reviews, Hub transfers, grants, share publishing, observer channels and their backend routes. Drop company payment and subscription refusals from machine selection. Keep vendor CLI usage and local account quotas separate.

- `desktop/lib/state/app_state.dart`

Keep the existing build compatible with renamed local setup command constants.

- `desktop/lib/web/onboarding/web_first_machine.dart`
- `desktop/test/web_first_machine_test.dart`

Retire company endpoints and download targets. Use reserved addresses for examples and test fixtures. Remove the company download action and sign-in commands from machine setup. Check local status instead.

- `desktop/lib/widgets/link_another_machine_dialog.dart`
- `desktop/test/machines_panel_test.dart`

Remove the company download action and sign-in commands from machine setup. Check local status instead.

- `desktop/lib/widgets/machine_picker_form.dart`
- `desktop/lib/widgets/machines_panel.dart`
- `desktop/test/link_another_machine_test.dart`

Remove the payment refusal expectations with the subscription gate.

- `desktop/test/machine_sharing_ended_test.dart`
- `mobile/test/ws/ws_conn_refused_test.dart`

Remove SSO, QR, email and machine account handoffs. Ignore old sessions and keep local startup, status and key management. Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Remove the dial and phone audio upload paths. Keep playback and local test transcribers. Check that recording needs neither a token nor a network request.

- `mobile/lib/api/api_client.dart`

Remove usage collectors, queues, report forwarding, feedback and privacy controls. Preserve local workspace callbacks without collecting or sending counts. Remove product report forwarding, preferences and their transport fixtures. Keep independent UI tests on local callbacks.

- `mobile/lib/phone/terminal_page.dart`

Run and document the local Comfy wrapper without the excluded AGPL source pin or installer.

- `store/agents/comfy-mcp/AGENTS.md`
- `store/agents/comfy-mcp/INTEGRATION.md`
- `store/agents/comfy-mcp/README.md`
- `store/agents/comfy-mcp/VERSIONS`
- `store/agents/comfy-mcp/harness.json`
- `store/agents/comfy-mcp/skills/comfy-mcp/SKILL.md`
- `store/agents/comfy-mcp/toolchain/studio_runtime.py`

Remove the AGPL upstream source pin and fetcher. Keep the MIT wrapper.

- `store/agents/comfy-mcp/THIRD_PARTY_NOTICES.md`
- `store/agents/comfy-mcp/store.json`
- `store/agents/comfy-mcp/toolchain/doctor.sh`
- `store/agents/comfy-mcp/toolchain/setup.sh`

Document the local prerequisites after the excluded download was removed.

- `store/agents/simskill/INTEGRATION.md`
- `store/agents/simskill/README.md`
- `store/agents/strudel/README.md`
- `store/agents/yosys/README.md`

Remove the EPL-2.0 SUMO wheel, source pin and build. Keep SimSkill.

- `store/agents/simskill/THIRD_PARTY_NOTICES.md`
- `store/agents/simskill/store.json`
- `store/agents/simskill/toolchain/setup.sh`
- `store/agents/simskill/upstream.lock.json`

Remove the AGPL REPL dependency and its installer. Keep the MIT wrapper.

- `store/agents/strudel/package-lock.json`
- `store/agents/strudel/package.json`
- `store/agents/strudel/toolchain/doctor.sh`
- `store/agents/strudel/toolchain/setup.sh`
- `store/agents/strudel/toolchain/test_scripts.py`

Remove the GPL Icarus Verilog download. Only use tools already installed.

- `store/agents/yosys/toolchain/setup.sh`
- `store/agents/yosys/toolchain/test_scripts.py`

Keep the studio sync tool from restoring the upstream fetcher to a wrapper without a source pin.

- `store/tools/sync-studios.mjs`

Remove the TUI account gate, handoff and sign-in continuations. Retire the end-to-end fixture requiring a company account. Remove the TUI measurement queue, event collection and delivery to the daemon.

- `tui/src/account_scope.rs`
- `tui/src/app.rs`
- `tui/src/devices.rs`
- `tui/src/main.rs`

Remove the TUI measurement queue, event collection and delivery to the daemon.

- `tui/src/viewer.rs`

Stop writing the daemon roster copy that only the removed server read.

- `daemons/tools/generate.mjs`


## Upstream hosts

The inventory uses bracketed dots so the addresses cannot be followed. The download buckets use `storage[.]googleapis[.]com`. The paths below are relative to the pinned tree.

None of these hosts remains in the tracked tree. `eileen/settings.mjs` and `eileen/audit.mjs` hold the company domains as split strings, so the relay setting and the audit can refuse them. One placeholder remains outside every build: `os/tests/public_update_transport.py` names a `harness-public-test-no-payload` bucket on `storage[.]googleapis[.]com` as a URL its VM test never fetches.

### ac[.]autonomous[.]ai

Removed in `website/README.md`, `website/next.config.js`.

### api-grid[.]autonomous[.]ai

Removed in `cli/src/lib/__fixtures__/fakeGrid.ts`, `cli/src/lib/engineLaunch.spec.ts`, `cli/src/lib/gridAssignment.spec.ts`, `cli/src/lib/gridEnsure.spec.ts`, `cli/src/lib/gridLaunch.spec.ts`, `cli/src/lib/localModels.spec.ts`, `cli/src/lib/localModels.ts`.

### api-grid[.]autonomousdev[.]xyz

Removed in `docs/plans/2026-09-15-006-harness-grid-websearch-e2e-plan.md`.

### api[.]deepgram[.]com

Removed in `backend/src/lib/deepgramListen.ts`.

### apiv2[.]autonomous[.]ai

Removed in `backend/.env.example`, `backend/src/config/env.ts`, `backend/src/lib/db/seed.test.ts`, `backend/src/lib/ssoAuth.test.ts`, `backend/src/routes/gridProfile.test.ts`, `docs/plans/2026-09-15-006-harness-grid-websearch-e2e-plan.md`, `mobile/lib/viewer/email_code_api.dart`, `mobile/test/viewer/email_code_api_test.dart`, `os/tests/vm.py`.

### apiv2[.]staging[.]autonomousdev[.]xyz

Removed in `backend/.env.example`, `backend/src/config/env.ts`, `backend/src/lib/db/seed.test.ts`, `backend/src/lib/ssoAuth.test.ts`, `mobile/lib/viewer/email_code_api.dart`, `mobile/test/viewer/email_code_api_test.dart`.

### auth[.]autonomous[.]ai

Removed in `backend/.env.example`, `backend/src/config/env.ts`, `backend/src/lib/signInAttribution.ts`, `cli/src/cli.ts`, `cli/src/lib/loginCallback.spec.ts`, `cli/src/lib/loginCallback.ts`, `desktop/lib/screens/login_screen.dart`, `docs/plans/2026-09-26-001-mobile-zero-questions.md`, `tui/tests/welcome-composer.py`, `website/src/lib/signInAttribution.spec.ts`, `website/src/lib/signInAttribution.ts`, `website/src/proxy.ts`.

### auth[.]staging[.]autonomousdev[.]xyz

Removed in `backend/.env.example`, `backend/src/config/env.ts`, `backend/src/lib/sso.test.ts`.

### autonomous-code-prod-shard-00-00[.]x[.]mongodb[.]net

Removed in `backend/integration/atlasSnapshot.test.ts`.

### autonomous-code-prod-shard-00-01[.]x[.]mongodb[.]net

Removed in `backend/integration/atlasSnapshot.test.ts`.

### autonomous-code-prod-shard-00-02[.]x[.]mongodb[.]net

Removed in `backend/integration/atlasSnapshot.test.ts`.

### autonomous[.]ai

Removed in `.github/assets/readme/README.md`, `.github/assets/readme/site.mjs`, `SECURITY.md`, `backend/.env.example`, `backend/integration/dialUsageReview.test.ts`, `backend/src/analytics/productUsage.test.ts`, `backend/src/config/env.ts`, `backend/src/lib/accountName.test.ts`, `backend/src/lib/autonomousBff.test.ts`, `backend/src/lib/productUsage.test.ts`, `backend/src/lib/productUsage.ts`, `backend/src/lib/publicEmailDomains.test.ts`, `backend/src/routes/authMe.test.ts`, `cli/e2e/fleet.e2e.ts`, `cli/e2e/relay.e2e.ts`, `cli/src/backendSocket.spec.ts`, `cli/src/e2e/e2e.spec.ts`, `cli/src/engines/__fixtures__/other-runtime.golden.json`, `cli/src/engines/grok/runtimeProfile.spec.ts`, `cli/src/engines/grok/runtimeProfile.ts`, `cli/src/engines/opencode/tuiFlags.spec.ts`, `cli/src/lib/engineLaunch.spec.ts`, `cli/src/lib/gridAssignment.spec.ts`, `cli/src/lib/gridAttach.spec.ts`, `cli/src/lib/gridDerive.spec.ts`, `cli/src/lib/gridLaunch.spec.ts`, `cli/src/lib/gridLaunch.ts`, `cli/src/lib/gridWebMcp.ts`, `cli/src/lib/loginCallback.spec.ts`, `cli/src/lib/loginCallback.ts`, `cli/src/lib/newCommand.ts`, `cli/src/lib/runtimeProfileController.spec.ts`, `desktop/design/provider-settings-prototypes.html`, `desktop/design/rail-provider-pill.html`, `desktop/lib/widgets/pane_menu.dart`, `desktop/macos/Runner/Configs/AppInfo.xcconfig`, `desktop/test/cli_transcript_test.dart`, `desktop/test/grid_model_picker_test.dart`, `desktop/test/machine_sharing_form_test.dart`, `docs/plans/2026-09-14-004-harness-grid-plan.md`, `docs/plans/2026-09-27-006-mobile-first-setup.md`, `docs/plans/2026-10-14-people-dau-retention.md`, `docs/plans/2026-11-02-harness-shares-list-index-plan.md`, `docs/plans/2026-11-02-windows-bridge-pipe-plan.md`, `docs/plans/2026-11-02-windows-native-peer-lookup-plan.md`, `docs/plans/2026-11-03-dial-models-list-cap-plan.md`, `docs/plans/2026-11-03-hub-reports-hide-plan.md`, `docs/plans/2026-11-20-device-guide-page-design.md`, `docs/plans/2026-11-20-device-guide-page-plan.md`, `docs/plans/2026-11-23-dial-usage-counts-plan.md`, `docs/product-measurement.md`, `docs/research/2026-10-11-where-to-list-harness.md`, `docs/research/2026-10-14-mobile-app-tracking/index.html`, `docs/research/2026-10-14-mobile-onboarding/index.html`, `docs/superpowers/specs/2026-10-14-people-dau-retention-design.md`, `mobile/RELEASE.md`, `mobile/lib/phone/welcome/onboarding_copy.dart`, `mobile/lib/phone/welcome/scan_to_connect.dart`, `mobile/lib/phone/welcome/your_computer.dart`, `mobile/test/first_computer_flow_test.dart`, `mobile/test/phone_model_sheet_test.dart`, `mobile/test/phone_welcome_first_screen_test.dart`, `mobile/test/your_computer_test.dart`, `scripts/merge-validated-pr.py`, `scripts/tests/test_merge_validated_pr.py`, `store/agents/autonomous-grid/lib/fleet.mjs`, `store/agents/autonomous-grid/test/connect.test.mjs`, `store/agents/autonomous-grid/test/fleet.test.mjs`, `store/agents/autonomous-grid/test/nowake.test.mjs`, `store/agents/machine-monitor/toolchain/machines.mjs`, `tui/src/account.rs`, `tui/tests/fresh-user.py`, `website/next.config.js`, `website/scripts/check-harness-web.mjs`, `website/scripts/home-redirect.spec.ts`, `website/src/app/device/page.module.css`, `website/src/app/device/page.spec.tsx`, `website/src/app/device/page.tsx`, `website/src/lib/signInAttribution.spec.ts`, `website/src/lib/signInAttribution.ts`, `website/src/proxy.spec.ts`.

### campaign-api[.]autonomous[.]ai

Removed in `backend/.env.example`, `backend/src/config/env.ts`.

### campaign-api[.]staging[.]autonomousdev[.]xyz

Removed in `backend/.env.example`, `backend/src/config/env.ts`.

### cdn[.]autonomous[.]ai

Removed in `.github/assets/coding/README.md`, `.github/assets/readme/site.mjs`, `.github/workflows/ci.yml`, `.github/workflows/release-desktop.yml`, `.github/workflows/release.yml`, `.github/workflows/windows-desktop.yml`, `Makefile`, `cli/RELEASE.md`, `cli/scripts/connector-assets.mjs`, `cli/scripts/e2e/home-move-upgrade.sh`, `cli/scripts/install.ps1`, `cli/scripts/install.sh`, `cli/scripts/publish-cli-staging.sh`, `cli/scripts/publish-pty-payload.sh`, `cli/scripts/upload-cli.sh`, `cli/scripts/upload-install-ps1.sh`, `cli/scripts/upload-install-sh.sh`, `cli/scripts/windows-cli-e2e/evidence/s1-install.log`, `cli/scripts/windows-cli-e2e/evidence/s3-cdn.log`, `cli/scripts/windows-cli-e2e/evidence/s7-half.log`, `cli/scripts/windows-cli-e2e/fake-cdn.mjs`, `cli/scripts/windows-cli-e2e/fake-cdn.sh`, `cli/scripts/windows-cli-e2e/vm-cdn.ps1`, `cli/src/scripts/fakeCdn.spec.ts`, `cli/src/scripts/promotePtyPayload.spec.ts`, `cli/src/scripts/publishDesktopWindowsStaging.spec.ts`, `cli/src/scripts/publishPtyPayload.spec.ts`, `cli/src/scripts/uploadDesktopWindows.spec.ts`, `desktop/RELEASE.md`, `desktop/assets/connector-icons/NOTICE.txt`, `desktop/assets/devices/README.md`, `desktop/design/environment-setup-prototype.html`, `desktop/integration_test/device_app_install_native_test.dart`, `desktop/integration_test/device_app_install_windows_linux_native_test.dart`, `desktop/lib/bootstrap/environment_provisioner.dart`, `desktop/lib/devices/device_app_manifest.dart`, `desktop/lib/widgets/link_another_machine_dialog.dart`, `desktop/scripts/publish-desktop-windows-staging.sh`, `desktop/scripts/upload-desktop-linux.sh`, `desktop/scripts/upload-desktop-windows.sh`, `desktop/scripts/upload-desktop.sh`, `desktop/scripts/windows-e2e/e2e_tools.py`, `desktop/scripts/windows-e2e/test_e2e_tools.py`, `desktop/test/devices/device_app_installer_test.dart`, `desktop/test/devices/device_app_manifest_test.dart`, `desktop/test/environment_provisioner_test.dart`, `desktop/test/environment_provisioner_windows_test.dart`, `desktop/test/tauri_signature_test.dart`, `device-app/RELEASE.md`, `device-app/scripts/device-manifest.py`, `device-app/scripts/e2e/https-fake-cdn.py`, `device-app/scripts/e2e/linux-install.sh`, `device-app/scripts/e2e/linux.sh`, `device-app/scripts/e2e/windows.ps1`, `device-app/scripts/test_device_manifest.py`, `device-app/scripts/test_e2e_linux.py`, `device-app/src-tauri/src/install.rs`, `device-app/ui/src/gallery.ts`, `docs/performance/2026-10-02-desktop-download-verification.json`, `docs/plans/2026-09-27-006-mobile-first-setup.md`, `docs/plans/2026-11-13-device-menubar-design.md`, `docs/plans/2026-11-13-device-menubar-plan.md`, `docs/plans/2026-11-16-device-app-release-design.md`, `docs/plans/2026-11-16-device-app-release-plan.md`, `docs/plans/2026-11-17-desktop-installs-harness-device-design.md`, `docs/plans/2026-11-17-desktop-installs-harness-device-plan.md`, `docs/plans/2026-11-19-device-app-win-linux-plan.md`, `docs/plans/2026-11-20-device-guide-page-plan.md`, `docs/plans/2026-11-21-ci-win-linux-e2e-plan.md`, `docs/plans/2026-11-27-windows-follower-ram-plan.md`, `docs/superpowers/plans/2026-10-16-windows-native-cli.md`, `docs/superpowers/plans/2026-10-18-windows-desktop.md`, `docs/superpowers/plans/2026-10-19-windows-dial.md`, `docs/superpowers/plans/2026-10-19-windows-installer.md`, `docs/superpowers/specs/2026-10-16-windows-native-cli-design.md`, `docs/superpowers/specs/2026-10-18-windows-desktop-design.md`, `docs/superpowers/specs/2026-10-19-windows-installer-design.md`, `docs/testing/windows-cli-e2e.md`, `installer/src/flow.rs`, `installer/src/model.rs`, `mobile/assets/connector-icons/NOTICE.txt`, `os/platforms/omarchy/README.md`, `os/platforms/omarchy/provision.sh`, `pty/src/command.rs`, `scripts/desktop-release-candidate.py`, `scripts/tests/test_desktop_release_candidate.py`, `store/agents/machine-monitor/toolchain/machines.mjs`, `website/README.md`, `website/next.config.js`, `website/scripts/check-harness-web.mjs`, `website/scripts/desktop-install.sh`, `website/scripts/desktop-install.spec.ts`, `website/scripts/device-install.sh`, `website/scripts/device-install.spec.ts`, `website/scripts/upload-desktop-install-sh.sh`, `website/src/app/desktop/download-macos/route.spec.ts`, `website/src/app/desktop/download/linux-arm64/route.spec.ts`, `website/src/app/desktop/download/linux-x64/route.spec.ts`, `website/src/app/desktop/download/windows/route.spec.ts`, `website/src/app/device/DeviceDownload.spec.tsx`, `website/src/app/device/download-linux/route.spec.ts`, `website/src/app/device/download-macos/route.spec.ts`, `website/src/app/device/download-windows/route.spec.ts`, `website/src/app/device/page.spec.tsx`, `website/src/lib/desktopManifest.ts`, `website/src/lib/deviceRelease.spec.ts`, `website/src/lib/deviceRelease.ts`, `website/src/lib/installCommand.spec.ts`.

### deepgram[.]com

Removed in `docs/plans/2026-11-19-dial-voice-ten-minutes-timing.md`.

### developers[.]deepgram[.]com

Removed in `docs/plans/2026-11-19-dial-voice-ten-minutes-timing.md`, `docs/plans/2026-12-02-voice-german-design.md`.

### fleet[.]autonomous[.]ai

Removed in `website/README.md`, `website/next.config.js`.

### foo[.]harness[.]autonomous[.]ai

Removed in `backend/.env.example`.

### grid-llm[.]autonomousdev[.]xyz

Removed in `docs/plans/2026-09-15-006-harness-grid-websearch-e2e-plan.md`.

### grid[.]autonomous[.]ai

Removed in `cli/src/backendSocket.spec.ts`, `cli/src/e2e/e2e.spec.ts`, `cli/src/e2e/paneProbe.ts`, `cli/src/lib/__fixtures__/fakeGrid.ts`, `cli/src/lib/agentFrame.spec.ts`, `cli/src/lib/engineLaunch.spec.ts`, `cli/src/lib/gridAssignment.spec.ts`, `cli/src/lib/gridInstall.ts`, `cli/src/lib/gridLaunch.spec.ts`, `cli/src/lib/gridTarget.spec.ts`, `docs/plans/2026-11-14-e2e-harness-hygiene-design.md`, `docs/plans/2026-11-14-e2e-harness-hygiene-plan.md`.

### harness-api[.]autonomous[.]ai

Removed in `backend/scripts/fake-cursor-adapter.mjs`, `cli/.env.example`, `cli/README.md`, `cli/scripts/windows-cli-e2e/evidence/rf4-reinstall.log`, `cli/scripts/windows-cli-e2e/evidence/s5-login.log`, `cli/src/config/env.ts`, `cli/src/gateway/upstream.spec.ts`, `desktop/lib/core/config.dart`, `desktop/scripts/build-web-release.sh`, `desktop/test/daemon_tcp_port_test.dart`, `desktop/test/local_cli_discovery_test.dart`, `desktop/test/serial_port_lease_test.dart`, `desktop/test/trusted_pipe_test.dart`, `desktop/test/web_release_script_test.dart`, `desktop/tool/test_flavor.py`, `docs/architecture.md`, `docs/design/2026-10-03-harnessd.md`, `docs/plans/2026-09-15-006-harness-grid-websearch-e2e-plan.md`, `docs/plans/2026-11-21-dial-app-eval-plan.md`, `docs/research/2026-10-09-memory-architecture/research_notes/Harness memory architecture/harness_architecture.md`, `docs/superpowers/plans/2026-10-18-windows-desktop.md`, `mobile/lib/core/config.dart`, `mobile/lib/settings/config_store.dart`, `mobile/lib/viewer/direct_login.dart`, `os/setup.py`, `os/tests/vm.py`, `scripts/tests/test_website_only_release.py`, `tui/tests/welcome-composer.py`, `website/README.md`, `website/harness-web-release.json`, `website/src/lib/community/server.ts`.

### harness[.]autonomous[.]ai

Removed in `.claude-plugin/marketplace.json`, `.github/assets/readme/scenes/index.html`, `.github/workflows/release-desktop.yml`, `.github/workflows/release-web.yml`, `.github/workflows/release.yml`, `.github/workflows/website-checks.yml`, `Makefile`, `README.md`, `backend/.env.example`, `backend/src/config/env.ts`, `backend/src/lib/autonomousBff.test.ts`, `backend/src/lib/communityReports.ts`, `backend/src/lib/gzipJson.ts`, `backend/src/routes/jevRoute.ts`, `cli/.env.example`, `cli/README.md`, `cli/docker/harness-mcp/Dockerfile`, `cli/packages/harness-mcp/README.md`, `cli/packages/harness-mcp/index.mjs`, `cli/packages/harness-mcp/mcpb/manifest.json`, `cli/packages/harness-mcp/package.json`, `cli/scripts/install-cli.sh`, `cli/scripts/install.sh`, `cli/scripts/windows-cli-e2e/evidence/linux-install-2.log`, `cli/scripts/windows-cli-e2e/evidence/linux-install.log`, `cli/scripts/windows-cli-e2e/evidence/mac-install-2.log`, `cli/scripts/windows-cli-e2e/evidence/mac-install.log`, `cli/src/agentClient/help.ts`, `cli/src/cli.ts`, `cli/src/config/env.spec.ts`, `cli/src/config/env.ts`, `cli/src/lib/jev/jevClient.spec.ts`, `cli/src/lib/jev/jevClient.ts`, `cli/src/lib/launchOverrides.spec.ts`, `cli/src/lib/openrouter.ts`, `cli/src/lib/qrSignIn.ts`, `cli/src/scripts/install.spec.ts`, `cli/src/sharing/collaboration.spec.ts`, `cli/src/sharing/owner.ts`, `cli/src/testing/backendListeningPort.spec.ts`, `desktop/README.md`, `desktop/RELEASE.md`, `desktop/design/web-ux-audit/README.md`, `desktop/lib/auth/phone_sign_in.dart`, `desktop/lib/bootstrap/environment_provisioner.dart`, `desktop/lib/community/fork_project.dart`, `desktop/lib/community/hub_links.dart`, `desktop/lib/community/publish_project.dart`, `desktop/lib/core/desktop_build.dart`, `desktop/lib/core/phone_app_links.dart`, `desktop/lib/sharing/share_harness_dialog.dart`, `desktop/lib/widgets/add_phone_dialog.dart`, `desktop/scripts/build-web-release.sh`, `desktop/scripts/release-web.sh`, `desktop/scripts/upload-desktop.sh`, `desktop/scripts/verify-website-only-release.py`, `desktop/test/add_phone_dialog_test.dart`, `desktop/test/approval_sign_in_panel_test.dart`, `desktop/test/community_publish_test.dart`, `desktop/test/desktop_build_test.dart`, `desktop/test/login_screen_phone_test.dart`, `desktop/test/phone_sign_in_test.dart`, `desktop/test/shared_agent_page_test.dart`, `desktop/test/sign_in_step_flow_test.dart`, `desktop/tool/web_ux/scenarios/welcome.dart`, `device-app/RELEASE.md`, `device-app/src-tauri/src/app.rs`, `device-app/src-tauri/src/parity.rs`, `devices/harness-device/firmware/RELEASE.md`, `devices/harness-device/firmware/scripts/upload-flasher.sh`, `docs/architecture.md`, `docs/design/2026-10-11-agent-client.md`, `docs/hn-local-models.md`, `docs/plans/2026-09-27-006-mobile-first-setup.md`, `docs/plans/2026-09-27-007-share-links-and-comments.md`, `docs/plans/2026-09-27-009-download-and-machine-startup.md`, `docs/plans/2026-09-28-010-sharing-release.md`, `docs/plans/2026-10-15-002-agent-next-steps-plan.md`, `docs/plans/2026-11-13-device-claude-orca-plan.md`, `docs/plans/2026-11-13-device-menubar-design.md`, `docs/plans/2026-11-14-dial-pane-follow-plan.md`, `docs/plans/2026-11-14-e2e-free-port-race-plan.md`, `docs/plans/2026-11-15-dial-claude-app-follow-plan.md`, `docs/plans/2026-11-16-device-app-release-design.md`, `docs/plans/2026-11-16-device-app-release-plan.md`, `docs/plans/2026-11-16-orca-device-plugin-plan.md`, `docs/plans/2026-11-17-desktop-installs-harness-device-design.md`, `docs/plans/2026-11-17-desktop-installs-harness-device-plan.md`, `docs/plans/2026-11-19-device-app-win-linux-plan.md`, `docs/plans/2026-11-20-device-guide-page-design.md`, `docs/plans/2026-11-20-device-guide-page-plan.md`, `docs/product-direction.md`, `docs/research/2026-10-11-listing-submissions.md`, `docs/research/2026-10-11-where-to-list-harness.md`, `docs/research/2026-10-19-hub-tracking/index.html`, `docs/research/2026-10-19-mcp-domain-auth-deploy.md`, `docs/specs/2026-11-16-orca-device-plugin.md`, `docs/superpowers/plans/2026-10-19-windows-dial.md`, `docs/superpowers/plans/2026-10-19-windows-installer.md`, `docs/superpowers/specs/2026-10-16-hackathon-fo-samples-design.md`, `docs/superpowers/specs/2026-10-19-windows-installer-design.md`, `installer/src/windows.rs`, `mobile/lib/phone/welcome/connect_code.dart`, `mobile/lib/phone/welcome/onboarding_copy.dart`, `mobile/test/approve_sign_in_test.dart`, `mobile/test/phone_welcome_first_screen_test.dart`, `os/platforms/omarchy/install.sh`, `plugins/harness-device-orca/README.md`, `plugins/harness-device-orca/src/panel.test.tsx`, `plugins/harness-device-orca/src/panel.tsx`, `plugins/harness-device/.claude-plugin/plugin.json`, `plugins/harness-device/.codex-plugin/plugin.json`, `plugins/harness/.claude-plugin/plugin.json`, `plugins/harness/.codex-plugin/plugin.json`, `plugins/harness/.cursor-plugin/plugin.json`, `plugins/harness/README.md`, `plugins/harness/skills/harness/SKILL.md`, `provider/spec/schema/event.json`, `samples/hackathon-fo/README.md`, `server.json`, `store/agents/machine-monitor/store.json`, `store/spec/schema/harness.schema.json`, `store/spec/schema/verdict.schema.json`, `tui/README.md`, `tui/src/account.rs`, `tui/src/devices.rs`, `tui/tests/welcome-composer.py`, `website/Dockerfile.k8s`, `website/README.md`, `website/next.config.js`, `website/public/agents/index.html`, `website/public/llms.txt`, `website/public/os/README.md`, `website/public/os/index.html`, `website/public/robots.txt`, `website/public/sitemap.xml`, `website/scripts/agents-site.spec.ts`, `website/scripts/desktop-install.sh`, `website/scripts/desktop-redirect.spec.ts`, `website/scripts/device-install.sh`, `website/scripts/listings.spec.ts`, `website/src/app/app/page.spec.tsx`, `website/src/app/app/page.tsx`, `website/src/app/desktop/download-macos/route.spec.ts`, `website/src/app/desktop/download/linux-arm64/route.spec.ts`, `website/src/app/desktop/download/linux-x64/route.spec.ts`, `website/src/app/device/DeviceDownload.spec.tsx`, `website/src/app/device/download-linux/route.spec.ts`, `website/src/app/device/download-windows/route.spec.ts`, `website/src/app/device/page.tsx`, `website/src/app/download/page.spec.tsx`, `website/src/app/flash-circle.ps1/flash-circle.ps1`, `website/src/app/flash-circle.sh/flash-circle.sh`, `website/src/app/flash-circle.sh/route.ts`, `website/src/app/hub/layout.tsx`, `website/src/app/hub/sitemap.ts`, `website/src/app/pair/page.tsx`, `website/src/lib/community/bundle.ts`, `website/src/lib/community/hubMetrics.spec.ts`, `website/src/lib/community/share.spec.ts`, `website/src/lib/desktopManifest.ts`, `website/src/lib/installCommand.spec.ts`, `website/src/lib/installCommand.ts`, `website/src/lib/phoneApp.ts`, `website/src/lib/signInAttribution.spec.ts`, `website/src/lib/signInAttribution.ts`, `website/src/proxy.spec.ts`, `work/HUB-REVIEW-2026-10-07.md`.

### local-ac[.]autonomous[.]ai

Removed in `website/next.config.js`.

### local-harness[.]autonomous[.]ai

Removed in `website/next.config.js`, `website/src/lib/signInAttribution.spec.ts`.

### relay[.]autonomous[.]ai

Removed in `desktop/design/provider-settings-prototypes.html`.

### s3[-]autonomous-upgrade-3

Removed in `.github/workflows/desktop-internal-build.yml`, `.github/workflows/release-desktop.yml`, `.github/workflows/release-grid-runtime.yml`, `.github/workflows/release-node-runtime-windows.yml`, `.github/workflows/release-tmux-runtime.yml`, `.github/workflows/release.yml`, `.github/workflows/windows-desktop.yml`, `cli/.env.example`, `cli/RELEASE.md`, `cli/e2e/migration.e2e.ts`, `cli/scripts/install.ps1`, `cli/scripts/install.sh`, `cli/scripts/lib/build-label.sh`, `cli/scripts/promote-pty-payload.sh`, `cli/scripts/publish-cli-staging.sh`, `cli/scripts/publish-node-runtime-windows.sh`, `cli/scripts/publish-pty-payload.sh`, `cli/scripts/release-cli.sh`, `cli/scripts/upload-cli.sh`, `cli/scripts/upload-install-ps1.sh`, `cli/scripts/upload-install-sh.sh`, `cli/scripts/windows-ci/check-pty-signatures.ps1`, `cli/scripts/windows-cli-e2e/evidence/linux-install-2.log`, `cli/scripts/windows-cli-e2e/evidence/linux-install.log`, `cli/scripts/windows-cli-e2e/evidence/mac-install-2.log`, `cli/scripts/windows-cli-e2e/evidence/mac-install.log`, `cli/scripts/windows-cli-e2e/evidence/preflight.log`, `cli/scripts/windows-cli-e2e/evidence/s3-cdn.log`, `cli/scripts/windows-cli-e2e/fake-cdn.mjs`, `cli/src/config/env.ts`, `cli/src/scripts/fakeCdn.spec.ts`, `cli/src/scripts/installPs1.spec.ts`, `cli/src/scripts/publishCliStaging.spec.ts`, `cli/src/scripts/publishDesktopWindowsStaging.spec.ts`, `cli/src/scripts/publishNodeRuntimeWindows.spec.ts`, `cli/src/scripts/publishPtyPayload.spec.ts`, `cli/src/scripts/uploadDesktopWindows.spec.ts`, `cli/src/scripts/uploadInstallPs1.spec.ts`, `cli/src/scripts/windowsWorkflows.spec.ts`, `cli/src/tui/install.ts`, `desktop/RELEASE.md`, `desktop/lib/devices/device_app_manifest.dart`, `desktop/lib/update/desktop_updater.dart`, `desktop/scripts/build-macos-variants.py`, `desktop/scripts/publish-desktop-windows-staging.sh`, `desktop/scripts/publish-managed-grid-runtime.sh`, `desktop/scripts/publish-managed-node-runtime.sh`, `desktop/scripts/publish-managed-tmux-runtime.sh`, `desktop/scripts/release-desktop.sh`, `desktop/scripts/upload-desktop-linux.sh`, `desktop/scripts/upload-desktop-windows.sh`, `desktop/scripts/upload-desktop.sh`, `desktop/scripts/windows-e2e/e2e_tools.py`, `desktop/scripts/windows-e2e/test_e2e_tools.py`, `desktop/test/devices/device_app_manifest_test.dart`, `desktop/test/tauri_signature_test.dart`, `device-app/RELEASE.md`, `device-app/scripts/device-manifest.py`, `device-app/scripts/e2e/linux-install.sh`, `device-app/scripts/release-device.sh`, `device-app/scripts/test_device_manifest.py`, `device-app/scripts/test_release_device.py`, `device-app/src-tauri/src/types.rs`, `device-app/src-tauri/tauri.conf.json`, `devices/harness-device/firmware/RELEASE.md`, `devices/harness-device/firmware/scripts/upload-firmware.sh`, `devices/harness-device/firmware/scripts/upload-flasher.sh`, `devices/harness-pro/firmware/scripts/upload-firmware.sh`, `docs/performance/2026-10-02-desktop-download-verification.json`, `docs/performance/2026-10-02-single-macos-build.json`, `docs/plans/2026-11-16-device-app-release-design.md`, `docs/plans/2026-11-16-device-app-release-plan.md`, `docs/plans/2026-11-17-desktop-installs-harness-device-design.md`, `docs/plans/2026-11-17-desktop-installs-harness-device-plan.md`, `docs/plans/2026-11-19-device-app-win-linux-plan.md`, `docs/plans/2026-11-20-device-guide-page-plan.md`, `docs/plans/2026-11-21-linux-updates-verified-plan.md`, `docs/plans/2026-11-23-device-app-shown-name-plan.md`, `docs/plans/2026-11-27-windows-follower-ram-plan.md`, `docs/superpowers/plans/2026-10-16-windows-native-cli.md`, `docs/superpowers/plans/2026-10-18-windows-desktop.md`, `docs/superpowers/plans/2026-10-19-windows-dial.md`, `docs/superpowers/plans/2026-10-19-windows-installer.md`, `docs/superpowers/plans/2026-11-10-node-24-runtime.md`, `docs/superpowers/specs/2026-10-19-windows-installer-design.md`, `installer/build.rs`, `installer/src/model.rs`, `os/live_update.py`, `os/tests/public_update_transport.py`, `os/tests/update_pane_vm.py`, `scripts/desktop-release-candidate.py`, `scripts/tests/test_desktop_signature.py`, `scripts/verify-desktop-release.py`, `website/scripts/desktop-install.sh`, `website/scripts/desktop-install.spec.ts`, `website/scripts/device-install.sh`, `website/scripts/upload-desktop-install-sh.sh`, `website/src/app/desktop/download-macos/route.spec.ts`, `website/src/app/desktop/download/linux-arm64/route.spec.ts`, `website/src/app/desktop/download/linux-x64/route.spec.ts`, `website/src/app/device/download-linux/route.spec.ts`, `website/src/app/device/download-macos/route.spec.ts`, `website/src/app/device/download-windows/route.spec.ts`, `website/src/app/flash-circle.ps1/flash-circle.ps1`, `website/src/app/flash-circle.sh/flash-circle.sh`, `website/src/lib/desktopManifest.ts`, `website/src/lib/deviceRelease.ts`.

### staging[.]autonomousdev[.]xyz

Removed in `backend/.env.example`, `backend/README.md`, `backend/src/config/env.ts`, `backend/src/lib/autonomousBff.test.ts`.

### www[.]autonomous[.]ai

Removed in `.github/assets/readme/site.mjs`, `README.md`, `backend/README.md`, `backend/src/config/env.ts`, `backend/src/lib/connectorGateway.ts`, `backend/src/routes/connectors.test.ts`, `cli/packages/harness-mcp/mcpb/manifest.json`, `desktop/assets/devices/README.md`, `desktop/design/desktop-ui-migration.md`, `desktop/lib/devices/devices_screen.dart`, `desktop/lib/widgets/harness_start_page.dart`, `desktop/lib/widgets/link_another_machine_dialog.dart`, `desktop/lib/widgets/web_download_button.dart`, `desktop/test/harness_start_page_test.dart`, `desktop/test/machines_panel_test.dart`, `desktop/test/shared_agent_page_test.dart`, `docs/engines.md`, `docs/plans/2026-11-17-desktop-installs-harness-device-design.md`, `docs/plans/2026-11-20-device-guide-page-design.md`, `docs/plans/2026-11-20-device-guide-page-plan.md`, `docs/plans/2026-11-25-web-arm64-download-meet-harness-note.md`, `docs/research/2026-10-11-listing-submissions.md`, `mobile/RELEASE.md`, `mobile/lib/phone/privacy_policy.dart`, `mobile/test/phone_edge/settings_behavior_test.dart`, `provider/README.md`, `store/agents/devices/AGENTS.md`, `store/agents/devices/README.md`, `store/agents/devices/store.json`, `website/next.config.js`, `website/scripts/check-harness-web.mjs`, `website/scripts/desktop-redirect.spec.ts`, `website/scripts/home-redirect.spec.ts`, `website/src/app/device/page.spec.tsx`, `website/src/app/device/page.tsx`, `website/src/lib/signInAttribution.ts`.

## Test results

These results come from macOS on Apple Silicon, with Node 24.24.0, Rust 1.99.0 and Python 3.14.10. Each run used a throwaway home and temporary folder, the same suites at the head of this branch and at the pin, and no network. The branch's lower test counts come from the tests removed with their code.

| Suite | This branch | The pin |
| --- | --- | --- |
| `cli`: `npm ci`, `npm run build`, `npm test` (with `plugins/harness-device-vscode`) | 43,885 passed, 1 failed, 566 skipped | 44,837 passed, 1 failed, 564 skipped |
| `cli`: `npm run typecheck` | passes | not run |
| `eileen/*.test.mjs`, `eileen/audit.mjs` and `eileen/license-check.mjs` | 16 passed, 1 skipped outside Eileen; both checks pass | not present |
| `companions` | 1,838 passed | not compared |
| `daemons`: the card, generator and client tests that upstream CI runs | 35 passed, 1 skipped | not compared |
| `provider/example-provider` | 93 passed from `src/` | the same |
| `provider/reference-provider`, `provider/e2e`, `desktop/tool/browser_viewer`, 21 Store agents, 2 Store tools and 5 Store viewers | all pass | not compared |
| Rust: `term`, `serial`, `pty`, `installer` | 17, 15, 316 and 29 passed | not compared |
| Rust: `tui` | 928 passed | 955 passed |
| `scripts/tests` (upstream CI and release tooling) | 881 run, 56 failed, 11 errors | 881 run, 5 errors |
| Flutter: `desktop`, `mobile` | not run, no Flutter SDK | not run |

- The one CLI failure is `src/lib/tmuxPaneInfo.spec.ts`, which reads the command a tmux pane runs. It fails the same way at the pin on this machine.
- `provider/example-provider` fails one test, at the pin too, when the shell sets `ANTHROPIC_BASE_URL`. After a fresh build, Vitest also runs the compiled specs in `dist/`, and 8 replay tests in `dist/mapper.spec.js` fail, at the pin too.
- Three `tui` socket tests fail at the pin and on this branch when the temporary folder's path is longer than a Unix socket path allows. The counts above use a short `TMPDIR`.
- The device acknowledgement comparisons in `cli/vitest.config.ts` are skipped because they read the removed `backend/`.
- The plugin tests under `plugins/harness-device/test` and `plugins/harness-device-orca/src` need the Claude Code and Orca test runners, which are not in this tree. Upstream CI does not run them either.
- `scripts/tests` checks the upstream CI planner and release scripts, which Mesh does not use. Its failures that the pin does not have come from the removals: the planner still names files in the removed `backend/` and `website/`, does not place `eileen/`, `NOTICE` or `EILEEN.md`, and a release test copies `backend/scripts/release-be.sh`. The rest need an OpenSSL with Ed25519 keys, which macOS does not provide.

The list below comes from an earlier run of the pin in a sandbox where `ps` could not run. There the pin failed 138 CLI tests.

## Upstream CLI failures on macOS

Before the removals, the isolated checkout of the pin passed 44,680 tests, failed 138 and skipped 584. Vitest reported three unhandled errors. This list records the test and suite headings from that run. It includes suite hooks and combines repeated headings. Some process tests could not run `ps` in this environment.

<details>
<summary>Upstream failure headings by file</summary>

**`cli/src/authCommand.spec.ts`**

- signing out takes a person → logout from the sign-out button signs out, and harness.log names what asked and its parent

**`cli/src/cable/hosts/tabs.spec.ts`**

- tabs → under the person's own locale → ps prints a start the parser reads

**`cli/src/cable/hosts/vscodeTerminals.spec.ts`**

- the process table the match reads → this machine's holds this process under its parent
- the foreground group the page guard reads → this machine's: this process has a group, and its parent a foreground group

**`cli/src/cable/serial.real.spec.ts`**

- opens a port whose far end is raced without waiting in open()

**`cli/src/cliCommand.spec.ts`**

- CLI login/start command contract → starts without a saved session, serving this computer only, and never opens SSO
- CLI login/start command contract → rejects the removed join command with the two-step migration
- CLI login/start command contract → no longer has an analytics command (usage metering upload was removed)
- CLI login/start command contract → version --json prints the version and the pty protocol
- CLI login/start command contract → help lists harness hooks hermes in one line
- CLI login/start command contract → returns a nonzero status for an unknown command
- the processes this spec starts → a run that exits leaving processes behind is caught, and teardown ends every one
- the processes this spec starts → a run that does not end is ended at its deadline, with what it started, and is no leak
- start --repair beside a running daemon → provisions the managed grid for the daemon that is up, and still leaves the daemon itself alone
- start --repair beside a running daemon → a plain start beside a running daemon touches nothing
- status shows the daemon Node → {"version":"v24.22.2","managed":true,"migration":null}
- status shows the daemon Node → {"version":"v22.23.2","managed":true,"migration":"download-failed"}
- status shows the daemon Node → shows no row for a daemon too old to report it
- start --help → --help prints the start options and starts, stops and writes nothing
- start --help → -h prints the start options and starts, stops and writes nothing
- start beside a running daemon it has no sign-in to judge by → says it runs and exits, leaving the daemon up
- start beside a running daemon it has no sign-in to judge by → --restart stops it and starts over, as asked
- start beside a daemon that serves another account → stops it and starts over on the session that is on disk
- start beside a daemon that serves another account → starts without the backend: a session that already names its machine never calls it
- start beside a daemon that serves another account → starts without the backend even when the session has no machine id yet, on the computer id
- start beside a daemon that serves another account → leaves one that serves this session alone
- start -f with no master, when its core cannot start → says only the failure's kind, never its words or its stack, and exits 1
- harness service, through the CLI → installs, reports, stops through the platform and uninstalls
- the daemon's control calls, through the CLI → reaches the daemon only through localDaemonCall, never by a fetch of its loopback port
- the daemon's control calls, through the CLI → on mac and Linux makes them over the loopback where no socket can exist

**`cli/src/core/agents/externalOwner.real.spec.ts`**

- stopping an external native owner → stops a verified foreground job outside its child tree without restoring a terminal it no longer owns

**`cli/src/dsh/viewerLedger.spec.ts`**

- ViewerLedger → processStartedAt reads a real process and reports a dead one as null
- ViewerLedger → the default reaper really stops a leftover process group

**`cli/src/engines/kit/downloadMarker.spec.ts`**

- is a live process the marker names whose command line names the download, for that engine alone
- is no download for a missing, malformed, oversized or stale marker, or one that is not a file

**`cli/src/engines/kit/nativeInstallProcess.spec.ts`**

- waits for a private live Desktop download marker before using its installation

**`cli/src/engines/prepareNativeLaunch.spec.ts`**

- while Desktop Harness downloads the engine → holds a missing engine as an install while the download runs, and installs nothing beside it
- while Desktop Harness downloads the engine → holds an engine that fails its check while the download runs, rather than refusing what npm has written so far
- while Desktop Harness downloads the engine → holds what a probe that began during the download says against it, even when the download has ended since

**`cli/src/harnessd/leanBundle.spec.ts`**

- writing the lean bundle out → writes its files into a folder of its own, for its owner alone, claimed by this master, and returns its entry
- writing the lean bundle out → uses a folder that holds its bytes as it is, and replaces one that does not
- writing the lean bundle out → takes the folder another master of the same build wrote while it was writing its own
- writing the lean bundle out → says why its write could not be put in place, and leaves the next master to clear it
- writing the lean bundle out → removes every folder no live master claims, and every write a crash cut short, but never one a live master runs from
- writing the lean bundle out → leaves what it cannot remove, and what it cannot read, for a later master
- writing the lean bundle out → leaves alone, for a minute, any folder or write that just changed: another master may be at it now
- writing the lean bundle out → claims a folder before it checks its bytes, and claims its own write before it puts it in place
- writing the lean bundle out → keeps the claims of the live masters that run from a folder it replaces
- writing the lean bundle out → takes a claim made before this computer started for a dead master's, whoever has its pid now
- writing the lean bundle out → takes in its stride a write another master clears while this one looks at it
- writing the lean bundle out → removes its write when the disk fills part-way, and says why
- writing the lean bundle out → gives up a master's claim as it exits
- the fingerprint of a lean bundle → is the same for the bundle and the folder written from it, claims aside, and changes with any file

**`cli/src/harnessd/platform.spec.ts`**

- the default dependencies → take this process's user and environment unless told otherwise, the home given, and an absolute XDG_CONFIG_HOME only
- PlatformService over schtasks → cannot render a task without a launcher, and takes this process's user by default

**`cli/src/hookNotify.spec.ts`**

- hook notify terminal scope → keeps old boot authority unchanged when native ownership expires during registry staging
- hook notify terminal scope → falls back to registry.json when SessionStart cannot reach the adapter
- hook notify terminal scope → drops stale registry entries when boot marker predates this boot
- hook notify terminal scope → does not take a step of the wall clock for a reboot, and keeps every other agent
- hook notify: a session outside a pane → the hook exits within 300 ms when the daemon never answers

**`cli/src/hookServer.spec.ts`**

- process-owned hook server → the mod's inbox route → /api/hook/inbox holds a poll while no dial watches, and answers it 200 {} once one does
- refuses a binding changed during process resolution on /api/hook/wait

**`cli/src/leanEntry.spec.ts`**

- the lean bundle a release carries

**`cli/src/lib/appModels.spec.ts`**

- an engine started on a port it picks itself → starts ollama on port 0 and records the port the engine says it bound
- an engine started on a port it picks itself → starts llama.cpp on port 0 and records the port the engine says it bound
- an engine started on a port it picks itself → makes a model's log new at each start, so the port read is this run's
- an engine started on a port it picks itself → starts each run on a log of its own, which an engine still running from an earlier start never writes into
- an engine started on a port it picks itself → reads the whole port from a line that arrives in two writes
- an engine started on a port it picks itself → does not take the line llama.cpp printed before loading for its port

**`cli/src/lib/bootId.spec.ts`**

- naming this boot → reads this machine for real: an id on Linux and macOS, a moment elsewhere

**`cli/src/lib/callerPane.spec.ts`**

- reading the real processes and panes → reads this process's own parents from ps, nearest first
- reading the real processes and panes → finds the pane a command runs in, whatever its environment says, and refuses when it cannot be proven

**`cli/src/lib/daemonSpawnLock.spec.ts`**

- daemon spawn lock → reclaims a lock whose pid has been reused by another process generation

**`cli/src/lib/engineCommand.spec.ts`**

- a command → that ended in time is answered, though its end is heard after its time

**`cli/src/lib/engineInstall.user.spec.ts`**

- engine installation for a fresh OS user → waits for the download Desktop Harness has under way instead of installing a second time
- engine installation for a fresh OS user → ends the pane rather than install a second time when the wait for the download is interrupted

**`cli/src/lib/engineLaunch.spec.ts`**

- buildEngineLaunchArgv → runs the engine in /bin/sh's own process group when there is no terminal
- buildEngineLaunchArgv → runs the engine in /bin/bash's own process group when there is no terminal
- buildEngineLaunchArgv → runs the engine in /bin/zsh's own process group when there is no terminal

**`cli/src/lib/engineProcess.spec.ts`**

- startEngine → two starts are two processes, each leading a group of its own

**`cli/src/lib/engineRuns.spec.ts`**

- what ended → a pid that is another process by now leaves, by its start (real)
- another boot of the computer → this one is told by the system's own id, never by the time (real)

**`cli/src/lib/platformDaemon.spec.ts`**

- Windows → remembers a stop for as long as this computer runs, and any other start forgets it

**`cli/src/lib/processTree.spec.ts`**

- real processes → a child that left the engine's session is gone after the stop

**`cli/src/lib/registry.spec.ts`**

- registry remote display names → reclaims a crashed lock whose PID has been reused by another process generation
- registry across a reboot and pane loss → keeps every agent after a reboot, clearing only what a reboot actually kills
- registry across a reboot and pane loss → persists the grid launch across a reboot and forgets one it cannot trust

**`cli/src/lib/sessionRepair.spec.ts`**

- session repair — a Codex process names its own rollout → does not give a starting process the only sibling rollout before its own file opens
- session repair — a Codex process names its own rollout → reads a live process's open files, and binds the repair to the rollout it holds

**`cli/src/lib/sessionSearch/external.spec.ts`**

- OpenSessions → looks at the real machine by default, and finds nothing open for engines with no owners

**`cli/src/lib/sessionSearch/externals/support.spec.ts`**

- processes → lists the real machine: this very process is among them, with its own open files

**`cli/src/lib/tmuxBackend.spec.ts`**

- session variables on a real tmux server (audit M2) → starts the server with no value in its title, and the engine gets each value exactly
- session variables on a real tmux server (audit M2) → gives its options to the new session, never to another already on the server
- session variables on a real tmux server (audit M2) → respawns a pane, and a waiting one, with no value on any command line

**`cli/src/masterProcess.spec.ts`**

- a master started on cli.js → acts on this process by default

**`cli/src/messages/rpc.spec.ts`**

- one Agent Messages request on Windows → never sends the local credential to TCP when the daemon pipe is unavailable (dataDir=true)

**`cli/src/messages/service.sharedTabs.spec.ts`**

- messages across accounts, through a shared tab's relay → files through the shared tab → keeps a file this account's own machine is sending however many files Bob begins, refusing his past 30 at once RATE_LIMITED

**`cli/src/services/agentBrowser/setup.spec.ts`**

- Setup → the root step installs, from a root-only copy, exactly the bytes it verified, and removes the copy
- Setup → a pkg swapped while the password dialog is open is refused and nothing is installed

**`cli/src/testing/coreGateHangWatch.spec.ts`**

- listProcesses → lists this process with its parent and its group

**`cli/src/testing/dialAppEvalTierBEditor.spec.ts`**

- tier B's Cursor agents' processes → Cursor's own agent is a process of the fake Cursor's, with no terminal
- tier B's Cursor agents' processes → a Cursor agent started again in its session goes on in the same transcript, as one Cursor relaunched does
- tier B's Cursor agents' processes → a Cursor agent killed with its tab: its shell and its command go at once

**`cli/src/testing/dialAppEvalTierBIterm.spec.ts`**

- tier B's fake iTerm2, relaunched → a tab of it takes no keys, and typing into one throws: its keys went in through the app's stdin, which Node closed as it ended
- tier B's fake iTerm2, relaunched → each tab's fake iTerm2 and its server are noted to the daemon as they start: the server is launchd's once the fake iTerm2 ends, or from its start
- tier B's herdr server its client started, killed with its group → is killed while its pid is its own
- tier B's herdr client, killed at the driver's last resort → is killed while its pid is its own

**`cli/src/testing/dialAppEvalTierBOrca.spec.ts`**

- tier B's Orca agent whose hooks name no handle → a session whose hooks name no handle runs its hooks on its stand-in with no ORCA_TERMINAL_HANDLE
- tier B's Orca relaunch → a session first started after Orca's relaunch opens its pane on that relaunch's handle, as one it ran at its quit does
- tier B's Orca agent in the person's tmux, started → opens no pane of its own: its Orca pane runs tmux's client, so words typed to that handle reach no session, as in tier A
- tier B's Orca plugin → the plugin's environment is its home and /usr/bin:/bin alone, and its harness shim is inside the root and starts the CLI under the daemon's environment alone
- tier B's Orca plugin → the plugin the eval starts runs under the daemon's network guard, its environment its home, /usr/bin:/bin and the guard alone

**`cli/src/testing/fakeEngineHelpProbe.spec.ts`**

- the fake engines' help, held open → claude ["--help"]: which of its processes discovery takes for the engine is [false]
- the fake engines' help, held open → codex ["--help"]: which of its processes discovery takes for the engine is [false,false]
- the fake engines' help, held open → codex ["-h"]: which of its processes discovery takes for the engine is [false,false]
- the fake engines' help, held open → codex ["-c","x=1","--help"]: which of its processes discovery takes for the engine is [true,true]

**`cli/src/testing/fakeEngineUntil.spec.ts`**

- the fake Claude Code's session title → writes the title it was given in its process record, as the person's name for the session
- the fake Claude Code's session title → writes no name in its process record when given none
- the fake Claude Code's session title → names the title its conversation was given when a process given none goes on in it

**`cli/src/testing/fakeOrca.spec.ts`**

- the harness's fake Orca → a watch after endWatch prints no focus told before it, as Orca's after its quit: that terminal went with it
- the harness's fake Orca → a switch's echo still to come at endWatch is never told, as Orca's quit takes the pane with it
- the harness's fake Orca → endWatch ends a running watch-focus
- the harness's fake Orca → tells and ends its watches and echoes by the pid and start time each noted, asking nothing of another process

**`cli/src/testing/reaperProcess.spec.ts`**

- the worker's reaper and a process left in a root's folder → ends a process whose folder is in a root it was told, and leaves one in a folder whose name only begins the root's
- the worker's reaper and a process left in a root's folder → ends a Codex app server a pid file in a root it was told names, though nothing of the worker still runs
- the worker's reaper and a process left in a root's folder → ends the updater Codex records beside its app server, the server's parent, though nothing of the worker still runs
- the worker's reaper and a process left in a root's folder → never ends an app server's parent no pid file in the root records: the person's own updater
- the worker's reaper and a process left in a root's folder → ends a Codex app server though another pid file in the root names a pid no machine gives
- the worker's reaper and a process left in a root's folder → takes a working folder only from a process of its own account

**`cli/src/testing/rootProcesses.spec.ts`**

- endRootProcesses → ends a group that left its parent and a process of the caller's own group, and nothing else
- endRootProcesses → ends a process left in the root whose command line names nothing, and none in a folder whose name begins the root's
- a Codex app server a pid file in the root names → in a real root → is ended with the updater Codex records beside it, its parent, though both left the test's tree
- a Codex app server a pid file in the root names → in a real root → never ends the app server's parent no pid file in the root records: the person's own updater
- a Codex app server a pid file in the root names → in a real root → is ended by the close sweep, though it left the test's tree, names nothing of the root and works outside it
- a Codex app server a pid file in the root names → in a real root → is ended though another pid file names a pid no machine gives
- a Codex app server a pid file in the root names → in a real root → is never the worker a pid file names, as e2e/harness/sharedCodex.ts writes one

**`plugins/harness-device-vscode/gate/throwawayApp.test.ts`**

- the throwaway's processes → kills what carries the root's name, its child and a shell still the one reported, and nothing else
- the throwaway's processes → sweeps the root of a run that has ended, and leaves a running run's

**`plugins/harness-device-vscode/src/inputs.test.ts`**

- nodeInputs → watch tells the name of an entry made in its folder; after its close it tells nothing

</details>
