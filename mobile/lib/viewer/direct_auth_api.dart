import 'package:dio/dio.dart';

import '../auth/sign_in_provider.dart';
import '../core/config.dart';

/// A sign-in or refresh that produced no usable session.
class DirectAuthException implements Exception {
  const DirectAuthException(
    this.message, {
    this.signedOut = false,
    this.unreachable = false,
  });

  final String message;

  /// The session is gone for good: retrying cannot help, only signing in again.
  final bool signedOut;

  /// The request never reached the backend — no connection, no name lookup — so nothing it
  /// carried was spent, and the same request may be sent again.
  final bool unreachable;

  @override
  String toString() => message;
}

/// What `/api/auth/exchange`, `/api/auth/refresh` and `/api/auth/handoff/redeem` hand back.
class IssuedTokens {
  const IssuedTokens({
    required this.token,
    this.refreshToken,
    this.expiresIn,
    this.autonomousEnv,
    this.clientId,
  });

  final String token;
  final String? refreshToken;

  /// Seconds.
  final int? expiresIn;
  final String? autonomousEnv;

  /// The auth-service client an exchange issued these to, which every refresh must name again.
  /// Null is the backend's configured one — and what a backend from before the clients were
  /// split answers, so this is kept as answered, never assumed from what was asked for.
  final String? clientId;

  static IssuedTokens? fromData(Object? data) {
    if (data is! Map) return null;
    final token = data['token'], refresh = data['refreshToken'];
    final expiresIn = data['expiresIn'], env = data['autonomousEnv'];
    final clientId = data['clientId'];
    if (token is! String || token.isEmpty) return null;
    return IssuedTokens(
      token: token,
      refreshToken: refresh is String && refresh.isNotEmpty ? refresh : null,
      expiresIn: expiresIn is int && expiresIn > 0 ? expiresIn : null,
      autonomousEnv: env is String ? env : null,
      clientId: clientId is String && clientId.isNotEmpty ? clientId : null,
    );
  }
}

class DirectAuthApi {
  DirectAuthApi({required this.config, Dio? dio});
  final AppConfig config;
  static const ssoClientId = 'harness-mobile';

  Future<({String authorizeUrl, String tx})> authorizeNative(
    String redirectUri, {
    required SignInProvider provider,
  }) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  Future<IssuedTokens> exchange({
    required String code,
    required String state,
    required String tx,
  }) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  Future<IssuedTokens> redeemHandoff(
    String code, {
    required String label,
  }) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  Future<void> revoke(String refreshToken) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  Future<IssuedTokens> refresh(
    String refreshToken, {
    required String autonomousEnv,
    String? clientId,
  }) async =>
      throw UnsupportedError('Account sign-in is unavailable.');
}
