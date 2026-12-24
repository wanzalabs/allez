import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';
import 'package:allez_example/config.dart';

/// Scripted moderation scenario for device tests
/// (`ALLEZ_SCRIPT=moderation`). Every step logs a
/// `ALLEZ_SCRIPT` line.
///
/// - host: accepts the co-host request; mutes the co-host's video 25 s after
///   its track appears (the test driver takes the viewer offline around
///   then, so the mute arrives in a resume diff); lifts the hold 20 s later;
///   kicks with a 10 s ban 15 s after that; ends the room 5 s after the
///   co-host rejoins.
/// - viewer: requests co-hosting, publishes, switches its camera off and on
///   again; tries to switch the muted camera on (must be refused by the
///   server); switches it on once the hold is lifted; after the kick rejoins
///   at once (refused: banned), after the ban (admitted), and after the end
///   (refused: room closed).
final class ModerationScript {
  /// Starts the script for [room].
  ModerationScript(this.room) {
    _subs.add(room.events.listen(_onEvent));
    if (!ExampleConfig.isHost) _after(5, _request);
  }

  /// The room.
  final LiveRoom room;
  final _subs = <StreamSubscription<RoomEvent>>[];
  final _timers = <Timer>[];
  String? _cohost;
  var _kicked = false;
  LiveRoom? _rejoined;

  void _log(String line) => debugPrint('ALLEZ_SCRIPT $line');

  void _after(int seconds, FutureOr<void> Function() f) =>
      _timers.add(Timer(Duration(seconds: seconds), () => unawaited(_run(f))));

  Future<void> _run(FutureOr<void> Function() f) async {
    try {
      await f();
    } on ServerException catch (e) {
      _log('server refused: ${e.code.name} reason=${e.reason}');
    } on AllezException catch (e) {
      _log('failed: ${e.message}');
    }
  }

  Future<void> _request() async {
    await room.cohost.request(message: 'scripted');
    _log('requested co-hosting');
  }

  void _onEvent(RoomEvent e) =>
      ExampleConfig.isHost ? _onHostEvent(e) : _onViewerEvent(e);

  // ---- host ----------------------------------------------------------------

  void _onHostEvent(RoomEvent e) {
    switch (e) {
      case InviteReceived(:final invite)
          when invite.kind == LiveInviteKind.request:
        _log('accepting ${invite.from}');
        unawaited(_run(() => room.cohost.accept(invite.id)));
      case TrackPublished(:final track)
          when track.kind == LiveTrackKind.video && _cohost == null:
        final who = _cohost = track.ownerId;
        _log('co-host video ${track.id}; muting in 25 s');
        _after(25, () async {
          await room.moderation.mute(who, LiveTrackKind.video);
          _log('muted $who video; lifting the hold in 20 s');
          _after(20, () async {
            await room.moderation.mute(
              who,
              LiveTrackKind.video,
              allowUnmute: true,
            );
            _log('lifted the hold; kicking in 15 s');
            _after(15, () async {
              _kicked = true;
              await room.moderation.kick(
                who,
                reason: 'scripted',
                ban: const Duration(seconds: 10),
              );
              _log('kicked $who with a 10 s ban');
            });
          });
        });
      case TrackPublished(:final track):
        _log('track ${track.id} published paused=${track.paused}');
      case TrackUpdated(:final track):
        _log('track ${track.id} paused=${track.paused}');
      case ParticipantLeft(:final participant) when participant.id == _cohost:
        _log('${participant.id} left');
      case ParticipantJoined(:final participant)
          when _kicked && participant.id == _cohost:
        _log('${participant.id} rejoined; ending the room in 5 s');
        _after(5, () async {
          await room.moderation.endRoom();
          _log('ended the room');
        });
      default:
    }
  }

  // ---- viewer --------------------------------------------------------------

  void _onViewerEvent(RoomEvent e) {
    final self = room.state.value.selfId;
    switch (e) {
      case RoleChanged(:final participant)
          when participant.id == self && participant.role == LiveRole.cohost:
        _log('promoted; publishing');
        unawaited(
          _run(() async {
            final id = await room.local.publishCamera(
              CameraOptions(frontFacing: ExampleConfig.camera == 'front'),
            );
            _log('published track=$id');
            _after(8, () async {
              await room.local.setCameraEnabled(enabled: false);
              _log('camera off');
              _after(5, () async {
                await room.local.setCameraEnabled(enabled: true);
                _log('camera on again');
              });
            });
          }),
        );
      case MutedByModerator(:final kind, :final by, :final allowUnmute):
        _log(
          'muted ${kind.name} by $by allowUnmute=$allowUnmute '
          'cameraEnabled=${room.local.cameraEnabled}',
        );
        _after(3, () async {
          _log('trying to switch the camera back on');
          await room.local.setCameraEnabled(enabled: true);
          _log('camera back on (unexpected)');
        });
      case UnmuteAllowed(:final kind):
        _log(
          'may unmute ${kind.name}; cameraEnabled=${room.local.cameraEnabled}',
        );
        _after(1, () async {
          await room.local.setCameraEnabled(enabled: true);
          _log('camera on after the hold was lifted');
        });
      case Kicked(:final reason, :final bannedUntil):
        _log('kicked reason=$reason bannedUntil=$bannedUntil');
        _after(1, () => _rejoin('during the ban'));
        _after(14, () => _rejoin('after the ban'));
      case ConnectionStateChanged(:final state, :final reason):
        _log('connection ${state.name} ${reason ?? ''}');
      default:
    }
  }

  Future<void> _rejoin(String when) async {
    _log('rejoining $when');
    try {
      final next = await LiveRoom.connect(
        url: Uri.parse(ExampleConfig.url),
        tokenProvider: () async => ExampleConfig.token,
      );
      _rejoined = next;
      _log('rejoined $when');
      _subs.add(
        next.events.listen((e) {
          switch (e) {
            case RoomEnded():
              _log('room ended');
            case ConnectionStateChanged(:final state, :final reason):
              _log('rejoined room connection ${state.name} ${reason ?? ''}');
              if (state == LiveConnectionState.disconnected) {
                _after(2, () => _rejoin('after the end'));
              }
            default:
          }
        }),
      );
    } on ServerException catch (e) {
      _log('rejoin $when refused: ${e.code.name} reason=${e.reason}');
    }
  }

  /// Stop the script.
  Future<void> dispose() async {
    for (final t in _timers) {
      t.cancel();
    }
    for (final s in _subs) {
      await s.cancel();
    }
    await _rejoined?.disconnect();
  }
}
