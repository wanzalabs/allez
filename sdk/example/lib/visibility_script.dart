import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';
import 'package:allez_example/config.dart';
import 'package:allez_example/tile_mode.dart';

/// Scripted visibility check (`ALLEZ_SCRIPT=visibility`).
/// - host: logs per-layer send stats every 3 s (`ALLEZ_OUT`).
/// - viewer: once subscribed, shows the tile full for 10 s, small for
///   12 s, hidden for 10 s, then full again; logs each step. The test
///   driver then backgrounds and foregrounds the app.
final class VisibilityScript {
  /// Starts the script for [room].
  VisibilityScript(this.room) {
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
    if (_started || room.subscriptions.value.isEmpty) return;
    _started = true;
    _log('subscribed; tile full');
    var at = 0;
    for (final (wait, mode) in const [
      (10, TileMode.small),
      (12, TileMode.hidden),
      (10, TileMode.full),
    ]) {
      at += wait;
      _timers.add(
        Timer(Duration(seconds: at), () {
          tileMode.value = mode;
          _log('tile ${mode.name}');
        }),
      );
    }
    _timers.add(Timer(Duration(seconds: at + 10), () => _log('steps done')));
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
