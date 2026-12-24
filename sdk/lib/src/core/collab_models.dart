import 'package:meta/meta.dart';

/// One shared room-state value.
@immutable
final class LiveStateEntry {
  /// Creates an entry.
  const LiveStateEntry({
    required this.value,
    required this.revision,
    required this.by,
  });

  /// The JSON value (map, list, string, number or bool).
  final Object? value;

  /// The key's revision; pass it as `ifRevision` to update safely.
  final int revision;

  /// Who wrote it last.
  final String by;

  @override
  bool operator ==(Object other) =>
      other is LiveStateEntry &&
      other.revision == revision &&
      other.by == by &&
      other.value == value;

  @override
  int get hashCode => Object.hash(revision, by);
}

/// One chat message.
@immutable
final class LiveChatMessage {
  /// Creates a message.
  const LiveChatMessage({
    required this.id,
    required this.from,
    required this.text,
    required this.sentAt,
    this.replyTo,
    this.mentions = const [],
  });

  /// Server message id.
  final String id;

  /// Sender's user id.
  final String from;

  /// Text.
  final String text;

  /// Server time it was posted.
  final DateTime sentAt;

  /// Id of the message this replies to.
  final String? replyTo;

  /// Mentioned user ids.
  final List<String> mentions;

  @override
  bool operator ==(Object other) => other is LiveChatMessage && other.id == id;

  @override
  int get hashCode => id.hashCode;
}
