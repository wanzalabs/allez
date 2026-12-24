import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/core/room_event.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;

/// Moderation: roles, kick, mute, end the room. Everything is enforced by
/// the server; calls without the needed capability fail with
/// [ServerException] (`forbidden`).
final class RoomModeration {
  /// Created by `LiveRoom`.
  RoomModeration(this._port);

  final RoomPort _port;

  /// Promote an audience member to co-host, or demote a co-host to
  /// audience. A demoted user's camera and microphone are stopped by the
  /// server.
  Future<void> setRole(String userId, LiveRole role) {
    final wireRole = switch (role) {
      LiveRole.cohost => 'cohost',
      LiveRole.audience => 'audience',
      LiveRole.host || LiveRole.hidden => throw ArgumentError.value(
        role,
        'role',
        'only cohost and audience can be set',
      ),
    };
    return _request(wire.MessageTypes.roleSet, {
      'user_id': userId,
      'role': wireRole,
    });
  }

  /// Remove [userId] from the room. With [ban] they can't rejoin until it
  /// has passed; without one they may rejoin at once.
  Future<void> kick(String userId, {String? reason, Duration? ban}) =>
      _request(wire.MessageTypes.participantKick, {
        'user_id': userId,
        if (reason != null) 'reason': reason,
        if (ban != null) 'ban_ms': ban.inMilliseconds,
      });

  /// Mute [userId]'s audio or video (camera and screen). The server stops
  /// forwarding at once. Unless [allowUnmute], they can't switch it back
  /// on; call again with `allowUnmute: true` to lift that.
  Future<void> mute(
    String userId,
    LiveTrackKind kind, {
    bool allowUnmute = false,
  }) => _request(wire.MessageTypes.mediaMute, {
    'user_id': userId,
    'kind': kind.name,
    'allow_unmute': allowUnmute,
  });

  /// Mute everyone with one of [roles] (never the host or yourself).
  Future<void> muteAll(
    LiveTrackKind kind, {
    Set<LiveRole> roles = const {LiveRole.cohost, LiveRole.audience},
    bool allowUnmute = false,
  }) => _request(wire.MessageTypes.mediaMuteAll, {
    'kind': kind.name,
    'roles': [
      for (final r in roles)
        if (r == LiveRole.cohost || r == LiveRole.audience) r.name,
    ],
    'allow_unmute': allowUnmute,
  });

  /// Ask [userId] to switch their audio or video on; without one, everyone
  /// who may send it and has it off, but the hosts. They get [UnmuteAsked].
  /// Nobody can switch on someone else's microphone or camera.
  Future<void> askUnmute(LiveTrackKind kind, {String? userId}) =>
      _request(wire.MessageTypes.mediaAskUnmute, {
        'kind': kind.name,
        if (userId != null) 'user_id': userId,
      });

  /// End the room for everyone (needs `room:end`). Everyone is
  /// disconnected; the room id refuses joins for a while.
  Future<void> endRoom() => _request(wire.MessageTypes.roomEnd, {});

  Future<void> _request(String type, Map<String, dynamic> payload) {
    final signal = _port.signal ?? (throw const NotConnectedException());
    return signal.request<wire.Empty>(type, payload);
  }
}
