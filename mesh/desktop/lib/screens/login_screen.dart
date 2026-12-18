import 'package:flutter/widgets.dart';

import '../state/app_state.dart';

class LoginScreen extends StatelessWidget {
  const LoginScreen({super.key, required this.notifier});
  final AppNotifier notifier;

  @override
  Widget build(BuildContext context) => const Center(child: Text('Offline'));
}

Future<bool> showSignInSheet(
  BuildContext context,
  AppNotifier notifier, {
  String? reason,
  bool offerPhone = true,
}) async {
  return false;
}
