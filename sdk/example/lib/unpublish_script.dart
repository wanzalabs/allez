import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';
import 'package:allez_example/config.dart';

/// Scripted unpublish scenario (`ALLEZ_SCRIPT=unpublish`): the viewer
/// becomes co-host, publishes its camera, and stops it 10 s later; the host
/// must see the track go away with reason `unpublished`.
final class UnpublishScript {
  /// Starts the script for [room].
  UnpublishScript(this.room) {
    _sub = room.events.listen(_onEvent);
    if (!ExampleConfig.isHost) {
      _timers.add(
        Timer(const Duration(seconds: 5), () => unawaited(_request())),
      );
    }
  }

  /// The room.
  final LiveRoom room;
  late final StreamSubscription<RoomEvent> _sub;
  final _timers = <Timer>[];

  void _log(String line) => debugPrint('ALLEZ_SCRIPT $line');

  Future<void> _request() async {
    await room.cohost.request();
    _log('requested co-hosting');
  }

  void _onEvent(RoomEvent e) {
    final self = room.state.value.selfId;
    switch (e) {
      case InviteReceived(:final invite)
          when ExampleConfig.isHost && invite.kind == LiveInviteKind.request:
        unawaited(room.cohost.accept(invite.id));
      case TrackPublished(:final track) when ExampleConfig.isHost:
        _log('track ${track.id} from ${track.ownerId} published');
      case TrackUnpublished(:final track) when ExampleConfig.isHost:
        _log('track ${track.id} from ${track.ownerId} gone');
      case RoleChanged(:final participant)
          when participant.id == self && participant.role == LiveRole.cohost:
        unawaited(_publishThenStop());
      default:
    }
  }

  Future<void> _publishThenStop() async {
    final id = await room.local.publishCamera(
      CameraOptions(frontFacing: ExampleConfig.camera == 'front'),
    );
    _log('published track=$id');
    _timers.add(
      Timer(const Duration(seconds: 10), () async {
        await room.local.stopCamera();
        _log(
          'stopped camera; published=${room.local.publishedTrackIds} '
          'preview=${room.local.camera.value != null}',
        );
      }),
    );
  }

  /// Stop the script.
  Future<void> dispose() async {
    for (final t in _timers) {
      t.cancel();
    }
    await _sub.cancel();
  }
}
