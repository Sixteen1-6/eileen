import 'package:flutter/widgets.dart';

import '../../state/app_state.dart';

class PrivacySection extends StatelessWidget {
  const PrivacySection({super.key, required this.notifier});
  final AppNotifier notifier;

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}
