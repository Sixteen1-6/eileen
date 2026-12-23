import '../api/access_token_source.dart';
import '../auth/auth_session.dart';
import 'direct_auth_api.dart';
import 'email_code_api.dart';

class DirectAuth implements AccessTokenSource {
  DirectAuth({
    required this.session,
    required this.api,
    EmailCodeApi? emailCodes,
  }) : emailCodes = emailCodes ?? EmailCodeApi(config: api.config);

  final AuthSession session;
  final DirectAuthApi api;

  /// Where a session signed in with an emailed code is renewed — see [SessionIssuer].
  final EmailCodeApi emailCodes;

  Future<bool> hasSession() async => false;
  bool consumeFreshSignIn() => false;
  Future<void> signOut() async {}

  Future<void> signIn(
    IssuedTokens tokens, {
    SessionIssuer issuer = SessionIssuer.sso,
  }) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  @override
  Future<String> accessToken({bool force = false, String? failedToken}) async =>
      throw const DirectAuthException('No account configured.', signedOut: true);
}
