import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/harness_cli_runner.dart';
import 'sign_in_client.dart';
import 'sign_in_provider.dart';

class CliAuthStatus {
  final bool loggedIn;

  /// Signed in, but the CLI could not refresh the token just now (no network, SSO down). Still
  /// [loggedIn]: the session is on disk and the daemon runs on it; only the backend is out of reach.
  final bool offline;
  final String? computerId;
  final String? machineId;
  final String? autonomousEnv;

  const CliAuthStatus({
    required this.loggedIn,
    this.offline = false,
    this.computerId,
    this.machineId,
    this.autonomousEnv,
  });

  factory CliAuthStatus.fromJson(Map<String, dynamic> json) => CliAuthStatus(
    loggedIn: json['loggedIn'] == true,
    offline: json['offline'] == true,
    computerId: json['computerId'] as String?,
    machineId: json['machineId'] as String?,
    autonomousEnv: json['autonomousEnv'] as String?,
  );
}

/// Thrown when the `harness` CLI itself could not be run at all (the managed
/// runtime, installed launcher, and PATH are all unavailable) — distinct from
/// the CLI running fine and reporting "not signed in".
class CliNotAvailableException implements Exception {
  final String message;
  CliNotAvailableException(this.message);
  @override
  String toString() => message;
}

/// A test signed out through the real Harness CLI: `harness logout` would sign this computer out
/// for real, and every agent on it with it (10-27). An [Error], not an exception: the test is wrong,
/// and nothing should catch this and carry on.
class CliSignOutUnderTestError extends Error {
  @override
  String toString() =>
      'A test signed out through the real Harness CLI, which would sign this computer out for '
      'real. Give the app a fake sign-in client (AppNotifier(cliLogin: ...)), or CliLogin a fake '
      'runner.';
}

/// Talks to the local `harness` CLI for everything auth-related: whether this computer already has a
/// signed-in session, and driving `harness login --json`'s NDJSON event stream when it does not. The
/// CLI owns the SSO session end to end (`~/.harness/auth/session.json`) — this app never sees, stores,
/// or refreshes an access token itself.
class CliLogin implements SignInClient {
  CliLogin({HarnessCliRunner? runner});
  final ValueNotifier<String?> waitingNote = ValueNotifier(null);

  @override
  Future<CliAuthStatus> checkStatus() async => const CliAuthStatus(loggedIn: false);

  @override
  Future<void> login({
    required void Function(String url) onAuthorizeUrl,
    SignInProvider? provider,
  }) async => throw UnsupportedError('Account sign-in is unavailable.');

  @override
  void cancel() {}

  @override
  Future<void> logout() async {}
}
