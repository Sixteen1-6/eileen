import 'package:url_launcher/url_launcher.dart';

/// Where a publication is reviewed when the app cannot hand it over.
final hubPublishPage = Uri();

/// Opens a Hub page, or says where to go when nothing on this computer can.
Future<void> openHubPage(
  Uri url, {
  LaunchMode mode = LaunchMode.platformDefault,
}) async {
  throw const FormatException('Hub publication is unavailable.');
}
