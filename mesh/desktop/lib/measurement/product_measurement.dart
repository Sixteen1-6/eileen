import 'dart:math';

import 'package:flutter/foundation.dart';

import 'product_health_contract.dart';
export 'product_health_contract.dart';

enum ProductFlow {
  setup('setup'),
  setupHarness('setup_harness'),
  setupTmux('setup_tmux'),
  setupClipboard('setup_clipboard'),
  signIn('sign_in'),
  workspaceConnect('workspace_connect'),
  computerLink('computer_link'),
  remoteConnect('remote_connect'),
  viewerOpen('viewer_open'),
  updateCheck('update_check'),
  updateStage('update_stage'),
  appStart('app_start'),
  workspaceReady('workspace_ready'),
  viewerLoad('viewer_load'),
  updateApply('update_apply'),
  updateRelaunch('update_relaunch'),
  connectUser('connect_user'),
  connectAuto('connect_auto'),
  resumeRecovery('resume_recovery'),
  // The Add Phone card (widgets/phone_offer_card.dart), offered once per computer: begun when it is on
  // screen, ok by its Add Phone, cancelled by its ×, unknown when it goes another way.
  phoneOffer('phone_offer'),
  phoneOfferReturning('phone_offer_returning'),
  shareInvite('share_invite'),
  shareAccept('share_accept'),

  /// Import an agent running on this Mac (task #2379): started when its
  /// handoff preview shows, then imported, failed or cancelled.
  agentImport('agent_import'),

  /// A Team account's removal from this computer (anh Dee, 2026-11-10: every
  /// Team account goes): ok removed or already gone, failed when the system
  /// refused or kept it, cancelled at the admin prompt.
  teamAccountRemoval('team_account_removal'),
  // The same card offered once to a computer that never had it, after one of its own harnesses
  // finished a turn (`AppNotifier._offerPhoneAfterWork`): counted apart, so the two offers read apart.
  phoneOfferAfterWork('phone_offer_after_work'),
  // The same card offered when the person comes back after five minutes or more away to a harness
  // that waited on them, or one that finished (`AppNotifier._offerPhoneAway`), each counted apart.
  phoneOfferAwayWaited('phone_offer_away_waited'),
  phoneOfferAwayFinished('phone_offer_away_finished'),
  // The phone's own flows, listed so this enum names every flow the phone's copy does; the desktop
  // never begins them.
  signInScan('sign_in_scan'),
  signInGoogle('sign_in_google'),
  signInApple('sign_in_apple'),
  signInEmail('sign_in_email'),
  computerWait('computer_wait'),
  sessionOpen('session_open'),
  firstMessage('first_message'),
  notifyPermission('notify_permission');

  const ProductFlow(this.wire);
  final String wire;
  bool get beforeSignIn => index <= ProductFlow.signIn.index;

  /// The revision of the local CLI's report proxy that knows this flow's
  /// names, as [ProductHealthMeasure.vocabulary] — but its counts wait in the
  /// queue for that answer instead of being skipped ([ProductMeasurement]).
  int get vocabulary => switch (this) {
    phoneOffer => 3,
    phoneOfferReturning => 6,
    shareInvite || shareAccept => 5,
    agentImport => 7,
    teamAccountRemoval => 8,
    phoneOfferAfterWork || phoneOfferAwayWaited || phoneOfferAwayFinished => 4,
    _ => 1,
  };

  /// Ended only by what the person does, never by the 15-minute observation
  /// bound: the card waits beside the work until it is used or put away, and
  /// an Add Phone pressed after 15 minutes would otherwise be lost to unknown.
  bool get unbounded =>
      this == phoneOffer ||
      this == phoneOfferReturning ||
      this == phoneOfferAfterWork ||
      this == phoneOfferAwayWaited ||
      this == phoneOfferAwayFinished;
}

enum ProductOutcome { ok, failed, cancelled, unknown }

/// Why a Desktop sign-in that did not go through ended (`setup_desktop_sign_in_reason_<wire>`), once
/// per sign-in beside its outcome: the CLI's own result code, or what the app saw instead. Fixed
/// names only; the backend refuses any other (`PRODUCT_USAGE_SIGN_IN_END_REASONS`).
enum SignInEndReason {
  /// The person pressed Cancel, chose the other button, or the app closed meanwhile.
  cancelled('cancelled'),

  /// Nobody came back from the browser page within the CLI's five minutes: the person left, or
  /// finished there and the callback never reached the CLI.
  timeout('timeout'),

  /// The phone's QR ran out unscanned.
  expired('expired'),

  /// Turned down on the phone.
  denied('denied'),

  /// The CLI could not be started at all.
  cliUnavailable('cli_unavailable'),

  /// The CLI is too old for this way in.
  cliTooOld('cli_too_old'),

  /// The CLI ended without a result line: it crashed or was killed.
  noResult('no_result'),
  callbackError('callback_error'),
  exchangeFailed('exchange_failed'),
  backendError('backend_error'),
  authError('auth_error'),
  daemonBusy('daemon_busy'),
  daemonDidNotStop('daemon_did_not_stop'),
  ticketInvalid('ticket_invalid'),
  unavailable('unavailable'),

  /// A code not named here, or an error with none.
  other('other');

  const SignInEndReason(this.wire);
  final String wire;
}

/// Hachi's counters a window sends (docs/design/2026-11-12-hachi.md, Measures): the switch, the ways
/// in, the one notice it sends and the opens that failed. Names only, never a goal, harness or machine.
enum HachiMeasure {
  switchOn('ui_desktop_hachi_switch_on'),
  switchOff('ui_desktop_hachi_switch_off'),
  openShortcut('ui_desktop_hachi_open_shortcut'),
  openTab('ui_desktop_hachi_open_tab'),
  openPalette('ui_desktop_hachi_open_palette'),
  openWelcome('ui_desktop_hachi_open_welcome'),
  noticeGoalDone('hachi_notice_goal_done'),
  openFailedHomeAsleep('hachi_open_failed_home_asleep'),
  openFailedCreateFailed('hachi_open_failed_create_failed');

  const HachiMeasure(this.wire);
  final String wire;

  /// The proxy revision that forwards them (cli `APP_USAGE_VOCABULARY`).
  static const vocabulary = 10;
}

/// The Layout palette's choice (#5144): List or a grid shape, by name alone.
enum LayoutChoice {
  list('ui_desktop_layout_chosen_list'),
  grid('ui_desktop_layout_chosen_grid');

  const LayoutChoice(this.wire);
  final String wire;

  /// The proxy revision that forwards them (cli `APP_USAGE_VOCABULARY`).
  static const vocabulary = 11;
}

/// Where Add Phone was opened from, counted each time it opens
/// (`ui_desktop_add_phone_<wire>`): which way in, nothing else.
enum AddPhoneOpening {
  /// The Add Phone card's own button ([ProductFlow.phoneOffer]).
  offer('offer'),

  /// The title bar's phone: the native one on macOS, the tab row's elsewhere.
  titlebar('titlebar'),

  /// Harness ▸ Add Phone… in the macOS app menu, or a key bound to it there.
  menu('menu'),

  /// The account menu's Add Phone.
  account('account'),

  /// The Machines picker's Add Phone.
  machines('machines'),

  /// The `app.add_phone` command: `> add phone` in the palette, a key bound
  /// to it outside the macOS menu, the start guide's phone row (shown only
  /// without the New Harness box).
  command('command');

  const AddPhoneOpening(this.wire);
  final String wire;

  /// As [ProductFlow.phoneOffer]'s ([ProductFlow.vocabulary]).
  static const vocabulary = 3;
}

/// The widgets share these callbacks with the local workspace. No counters,
/// settings, timers or transport are attached in Mesh.
class ProductMeasurement extends ChangeNotifier {
  ProductMeasurement({required this.surface});
  final String surface;
  bool get sharing => false;
  int get observationGeneration => 0;
  ProductUsageContext? context;
  int get choiceRevision => -1;
  bool get healthEnabled => false;
  void Function(ProductOutcome) begin(ProductFlow flow) => (_) {};
  VoidCallback observer(ProductHealthMeasure measure) => () {};
  void health(ProductHealthMeasure measure) {}
  void healthOncePerDay(ProductHealthMeasure measure) {}
  void observedStartup(Duration elapsed) {}
  void milestone(ProductHealthMeasure measure) {}
  void addPhoneOpened(AddPhoneOpening from) {}
  void agentBrowserOpened() {}
  void hachiCounted(HachiMeasure measure) {}
  void layoutChosen(LayoutChoice choice) {}
  void addPhonePaired(AddPhoneOpening from) {}
  void phoneOfferSkipped(String reason) {}
  void firstRunStarted() {}
  void sharedInvites({required int sent, required int refused}) {}
  void firstRunReady(String machineId, String? agentId) {}
  void firstRunWork(String machineId, String agentId) {}
  void firstRunResponse(String machineId, String agentId) {}
  void setupShown() {}
  void setupHidden() {}
  void setupFacts(Map<ProductFlow, String> facts) {}
  void signInEnded(SignInEndReason reason) {}
  void setupDownload(String engine, {bool? ok, Duration? took}) {}
}

String newProductReceipt() {
  final random = Random.secure();
  final bytes = List.generate(16, (_) => random.nextInt(256));
  bytes[6] = (bytes[6] & 15) | 64;
  bytes[8] = (bytes[8] & 63) | 128;
  final h = bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
  return '${h.substring(0, 8)}-${h.substring(8, 12)}-${h.substring(12, 16)}-${h.substring(16, 20)}-${h.substring(20)}';
}
