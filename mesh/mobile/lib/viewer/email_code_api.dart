import 'package:dio/dio.dart';

import '../core/config.dart';
import 'direct_auth_api.dart';

class EmailCodeApi {
  EmailCodeApi({required this.config, Dio? dio});
  final AppConfig config;

  Future<void> sendCode(String email) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  Future<IssuedTokens> signIn({
    required String email,
    required String code,
  }) async =>
      throw UnsupportedError('Account sign-in is unavailable.');

  Future<IssuedTokens> refresh(String refreshToken) async =>
      throw UnsupportedError('Account sign-in is unavailable.');
}
