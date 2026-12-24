import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';
import 'package:allez_example/config.dart';

/// Scripted co-host scenario for device tests (`ALLEZ_SCRIPT=cohost`).
/// Every step logs a `ALLEZ_SCRIPT` line so a run can be checked from
/// logs alone.
///
/// - viewer: asks to co-host 5 s after joining; publishes its camera once
///   promoted; after being demoted, checks its camera was released and
///   that publishing again is refused.
/// - host: accepts every request; demotes the co-host 20 s after its track
///   appears.
final class CohostScript {
  /// Starts the script for [room].
  CohostScript(this.room) {
    _sub = room.events.listen(_onEvent);
    if (!ExampleConfig.isHost) {
      _timers.add(Timer(const Duration(seconds: 5), _request));
    }
  }

  /// The room.
  final LiveRoom room;
  late final StreamSubscription<RoomEvent> _sub;
  final _timers = <Timer>[];

  void _log(String line) => debugPrint('ALLEZ_SCRIPT $line');

  Future<void> _request() async {
    try {
      final id = await room.cohost.request(message: 'scripted');
      _log('requested invite=$id');
    } on AllezException catch (e) {
      _log('request failed: ${e.message}');
    }
  }

  void _onEvent(RoomEvent e) {
    final self = room.state.value.selfId;
    switch (e) {
      case InviteReceived(:final invite)
          when ExampleConfig.isHost && invite.kind == LiveInviteKind.request:
        _log('accepting ${invite.from}');
        unawaited(room.cohost.accept(invite.id));
      case RoleChanged(:final participant) when participant.id == self:
        _log('my role is now ${participant.role.name}');
        if (participant.role == LiveRole.cohost) {
          unawaited(_publish('after promotion'));
        } else if (participant.role == LiveRole.audience) {
          _timers.add(Timer(const Duration(seconds: 3), _afterDemotion));
        }
      case TrackPublished(:final track) when ExampleConfig.isHost:
        _log('co-host track ${track.id} published; demoting in 20 s');
        _timers.add(
          Timer(const Duration(seconds: 20), () async {
            _log('demoting ${track.ownerId}');
            await room.moderation.setRole(track.ownerId, LiveRole.audience);
          }),
        );
      case TrackUnpublished(:final track) when ExampleConfig.isHost:
        _log('co-host track ${track.id} gone');
      default:
    }
  }

  Future<void> _publish(String when) async {
    try {
      final id = await room.local.publishCamera(
        CameraOptions(frontFacing: ExampleConfig.camera == 'front'),
      );
      _log('published $when track=$id');
    } on AllezException catch (e) {
      _log('publish $when refused: ${e.message}');
    }
  }

  Future<void> _afterDemotion() async {
    _log('camera released=${room.local.camera.value == null}');
    await _publish('after demotion');
  }

  /// Stop the script.
  Future<void> dispose() async {
    for (final t in _timers) {
      t.cancel();
    }
    await _sub.cancel();
  }
}
