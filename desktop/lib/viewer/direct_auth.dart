import 'dart:async';

import '../api/access_token_source.dart';
import '../auth/auth_session.dart';
import 'direct_auth_api.dart';

class DirectAuth implements AccessTokenSource, SignInRevision {
  DirectAuth({required this.session, required this.api});

  final AuthSession session;
  final DirectAuthApi api;

  @override
  int get signInRevision => 0;

  void dispose() {}

  Future<bool> hasSession() async => false;
  bool consumeFreshSignIn() => false;
  Future<void> signOut() async {}

  Future<void> signIn(IssuedTokens tokens, {bool Function()? stillCurrent}) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  @override
  Future<String> accessToken({bool force = false, String? failedToken}) async =>
      throw const DirectAuthException('No account configured.', signedOut: true);
}
