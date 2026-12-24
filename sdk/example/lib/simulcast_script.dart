import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';
import 'package:allez_example/config.dart';

/// Scripted simulcast check (`ALLEZ_SCRIPT=simulcast`).
/// - host: logs per-layer send stats every 3 s (`ALLEZ_OUT`).
/// - viewer: once subscribed, watches uncapped for 10 s, caps the camera to
///   `r0` for 12 s, then uncaps. Its received size is in `ALLEZ_FRAMES`.
final class SimulcastScript {
  /// Starts the script for [room].
  SimulcastScript(this.room) {
    _sub = room.events.listen(_onEvent);
    if (ExampleConfig.isHost) {
      _timers.add(Timer.periodic(const Duration(seconds: 3), (_) => _logOut()));
    } else {
      room.subscriptions.addListener(_onSubscriptions);
    }
  }

  /// The room.
  final LiveRoom room;
  late final StreamSubscription<RoomEvent> _sub;
  final _timers = <Timer>[];
  var _started = false;

  void _log(String line) => debugPrint('ALLEZ_SCRIPT $line');

  Future<void> _logOut() async {
    for (final id in room.local.publishedTrackIds) {
      for (final l in await room.local.outboundLayers(id)) {
        debugPrint(
          'ALLEZ_OUT rid=${l.rid} bytes=${l.bytesSent} '
          '${l.width}x${l.height} fps=${l.fps}',
        );
      }
    }
  }

  void _onSubscriptions() {
    final video = room.subscriptions.value.keys.where(
      (id) => room.state.value.tracks[id]?.kind == LiveTrackKind.video,
    );
    if (_started || video.isEmpty) return;
    _started = true;
    final id = video.first;
    _log('subscribed to $id; layers=${room.state.value.tracks[id]?.layers}');
    _timers.add(
      Timer(const Duration(seconds: 10), () async {
        await room.layers.setMax(id, LiveLayer.r0);
        _log('capped to r0');
        _timers.add(
          Timer(const Duration(seconds: 12), () async {
            await room.layers.setMax(id, null);
            _log('uncapped');
          }),
        );
      }),
    );
  }

  void _onEvent(RoomEvent e) {
    if (e case SubscriptionLayerChanged(:final layer, :final reason)) {
      _log('receiving ${layer?.name ?? 'none'} ($reason)');
    }
  }

  /// Stop the script.
  Future<void> dispose() async {
    for (final t in _timers) {
      t.cancel();
    }
    room.subscriptions.removeListener(_onSubscriptions);
    await _sub.cancel();
  }
}
