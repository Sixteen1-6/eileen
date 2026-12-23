import 'dart:math';

import 'package:flutter/foundation.dart';


/// Mirrors `PRODUCT_USAGE_FLOWS` in backend/src/types/productUsage.ts; a wire name the backend
/// does not list rejects the whole report. Everything up to [signIn] can happen before an account.
enum ProductFlow {
  setup('setup'),
  setupHarness('setup_harness'),
  setupTmux('setup_tmux'),
  setupClipboard('setup_clipboard'),
  signInScan('sign_in_scan'),
  signInGoogle('sign_in_google'),
  signInApple('sign_in_apple'),
  signInEmail('sign_in_email'),
  signIn('sign_in'),
  workspaceConnect('workspace_connect'),
  computerLink('computer_link'),
  remoteConnect('remote_connect'),
  viewerOpen('viewer_open'),
  updateCheck('update_check'),
  updateStage('update_stage'),
  // From the backend's `HEALTH_FLOWS` (productHealthContract.ts), counted as the desktop counts them.
  appStart('app_start'),
  connectUser('connect_user'),
  connectAuto('connect_auto'),
  resumeRecovery('resume_recovery'),
  computerWait('computer_wait'),
  sessionOpen('session_open'),
  firstMessage('first_message'),
  notifyPermission('notify_permission');

  const ProductFlow(this.wire);
  final String wire;

  /// Whether a signed-out session that opted in may count it.
  bool get beforeSignIn => index <= ProductFlow.signIn.index;

  /// Mirrors `PRODUCT_USAGE_LONG_FLOWS`: a step that can take hours, whose over_1m is split further.
  bool get long => this == computerWait || this == firstMessage;
}

enum ProductOutcome { ok, failed, cancelled, unknown }

/// Mirrors `PRODUCT_USAGE_PHONE_SCREENS` in backend/src/types/productUsage.ts: the phone's two side
/// pages, Find and Computers.
enum PhoneScreen { find, computers }

/// Mirrors `PRODUCT_USAGE_SCREEN_OPENINGS`: a sideways swipe on the terminal, or anything the person
/// pressed instead — a key, a row, a screen reader's action.
enum ScreenOpening { swipe, button }

/// The widgets share these callbacks with the local workspace. No counters,
/// settings, timers or transport are attached in Mesh.
class ProductMeasurement extends ChangeNotifier {
  ProductMeasurement({required this.surface});
  final String surface;
  bool get sharing => false;
  int get observationGeneration => 0;
  Map<String, String>? context;
  bool get declined => true;
  void Function(ProductOutcome) begin(ProductFlow flow, {Duration elapsed = Duration.zero}) => (_) {};
  void Function(ProductOutcome) beginEach(List<ProductFlow> flows) => (_) {};
  void mark(ProductFlow flow, String measure) {}
  void screenOpened(PhoneScreen screen, ScreenOpening how) {}
  void setupFacts(Map<ProductFlow, String> facts) {}
}

String newProductReceipt() {
  final random = Random.secure();
  final bytes = List.generate(16, (_) => random.nextInt(256));
  bytes[6] = (bytes[6] & 15) | 64;
  bytes[8] = (bytes[8] & 63) | 128;
  final h = bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
  return '${h.substring(0, 8)}-${h.substring(8, 12)}-${h.substring(12, 16)}-${h.substring(16, 20)}-${h.substring(20)}';
}
