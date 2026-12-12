import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:path/path.dart' as p;

import 'hub_contract.dart';
import 'publish_conversation.dart';
import 'publish_files.dart';
import 'viewer_picture.dart';

/// A Hub draft of the project in [folder]: its portable files, the recent conversation, and notes
/// telling the person what to review or add before publishing. Nothing here publishes.
Future<Map<String, dynamic>> buildPublicationDraft({
  required String folder,
  required String title,
  required String engine,
  String? harnessId,
  Map<String, dynamic>? tail,
  String? viewerPicture,
}) async {
  final marker = hubHarnessMarkers[harnessId];
  final previous = await _openHarness(folder);
  final selection = await selectProjectFiles(
    folder,
    marker: marker,
    viewer: previous['viewerPath'] is String ? previous['viewerPath'] : null,
    original: _originalFiles(previous),
    picture: viewerPicture == null
        ? null
        : viewerPosterPage(title, viewerPicture),
  );
  final cover = viewerPicture == null
      ? null
      : 'data:image/jpeg;base64,$viewerPicture';
  final conversation = publicationTurns(tail);
  final hasMarker = selection.files.any((file) => file['path'] == marker);
  final agent = hubEngines[engine];
  return {
    'version': 1,
    'title': title.substring(0, min(100, title.length)),
    'description': previous['description'] is String
        ? previous['description']
        : '',
    'category': previous['category'] is String ? previous['category'] : 'Apps',
    'engine': ?agent,
    if (hasMarker) 'harnessId': harnessId,
    'files': selection.files,
    'viewerPath': selection.viewerPath,
    'conversation': conversation.isEmpty
        ? [
            {'role': 'user', 'text': ''},
          ]
        : conversation,
    if (previous['forkedFrom'] is String) 'forkedFrom': previous['forkedFrom'],
    if (selection.pictured && cover != null && cover.length <= hubMaxCoverChars)
      'cover': cover,
    'contextNote': [
      _conversationNote(conversation, tail),
      if (selection.pictured) 'The output is a picture of your viewer, taken just now. A fork opens the real thing.',
      if (selection.leftOut.isNotEmpty) _leftOutNote(selection.leftOut),
      if (!selection.scannedAll)
        'This folder is larger than one harness, so only part of it was read.',
      if (marker != null && !hasMarker)
        'Without $marker this is published as a general harness, not with its own viewer.',
      if (agent == null)
        'The Hub does not list $engine yet. Choose the closest agent.',
    ].join(' '),
  };
}

/// A fork's text files as they arrived, to tell its output apart from a new version of it.
Map<String, String> _originalFiles(Map<String, dynamic> previous) => {
  for (final file in (previous['files'] as List? ?? const []).whereType<Map>())
    if (file['path'] is String && file['content'] is String)
      file['path'] as String: file['content'] as String,
};

String _conversationNote(
  List<Map<String, String>> conversation,
  Map<String, dynamic>? tail,
) {
  if (tail?['hasMore'] == true) {
    return 'Recent conversation included. Review it and add any earlier context you want to publish.';
  }
  if (conversation.isEmpty) {
    return 'Add the conversation or a brief describing what you made.';
  }
  return 'Review the conversation before publishing.';
}

String _leftOutNote(List<String> leftOut) {
  final named = leftOut.take(3).join(', ');
  final more = leftOut.length > 3 ? ' and ${leftOut.length - 3} more' : '';
  return 'Left out $named$more: over the Hub\'s limits or not UTF-8 text. '
      'Choose a project folder here to pick the files yourself.';
}

/// The fork bundle a project came from, for its description, category and attribution.
Future<Map<String, dynamic>> _openHarness(String folder) async {
  final origin = File(p.join(folder, 'OPEN-HARNESS.json'));
  if (!await origin.exists() ||
      await origin.length() > 8100000 ||
      await FileSystemEntity.type(origin.path, followLinks: false) !=
          FileSystemEntityType.file) {
    return const {};
  }
  try {
    final decoded = jsonDecode(await origin.readAsString());
    return decoded is Map<String, dynamic> ? decoded : const {};
  } on FormatException {
    return const {}; // A fresh project is still publishable.
  }
}

abstract interface class PublicationHandoff {
  Uri get url;
  Future<void> close();

  static Future<PublicationHandoff> start(
    Map<String, dynamic> draft, {
    String origin = '',
  }) async => throw const FormatException('Hub publication is unavailable.');
}
