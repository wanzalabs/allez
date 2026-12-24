import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:flutter/foundation.dart';

/// Who is talking.
@immutable
final class LiveSpeakers {
  /// Who is talking.
  const LiveSpeakers({this.dominant, this.speaking = const {}});

  /// Nobody has spoken.
  static const none = LiveSpeakers();

  /// Who has the floor: the server's dominant speaker. It only changes to
  /// someone else, so it stays set through pauses.
  final String? dominant;

  /// Everyone speaking right now (user ids); empty in silence.
  final Set<String> speaking;

  /// Whether [userId] is speaking right now.
  bool isSpeaking(String userId) => speaking.contains(userId);

  @override
  bool operator ==(Object other) =>
      other is LiveSpeakers &&
      other.dominant == dominant &&
      setEquals(other.speaking, speaking);

  @override
  int get hashCode => Object.hash(dominant, Object.hashAllUnordered(speaking));

  @override
  String toString() => 'LiveSpeakers(dominant: $dominant, speaking: $speaking)';
}

/// Who is talking, from the server's speaker detection. Only
/// published microphones count.
final class RoomSpeakers extends ValueNotifier<LiveSpeakers> {
  /// Created by `LiveRoom`.
  RoomSpeakers() : super(LiveSpeakers.none);

  /// A `room.speakers` event.
  void onEvent(wire.RoomSpeakersEvent e) {
    value = LiveSpeakers(dominant: e.dominant, speaking: e.speaking.toSet());
  }

  /// A fresh join: the server resends who is talking if anyone is.
  void reset() => value = LiveSpeakers.none;
}
