import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';

/// Scripted data-saver check for a viewer (`ALLEZ_SCRIPT=saver`): with every track flowing, steps the data saver through L2,
/// L4 (audio only) and off, 15 s each from 20 s after joining. Logs
/// `ALLEZ_SCRIPT` lines; levels arrive as `ALLEZ_EVENT quality level`.
final class SaverScript {
  /// Starts the script for [room].
  SaverScript(this.room) {
    for (final (at, level) in const [
      (20, LiveLevel.l2),
      (35, LiveLevel.l4),
      (50, LiveLevel.l0),
    ]) {
      _timers.add(Timer(Duration(seconds: at), () => _set(level)));
    }
    _timers.add(Timer(const Duration(seconds: 65), () => _log('steps done')));
  }

  /// The room.
  final LiveRoom room;
  final _timers = <Timer>[];

  void _log(String line) => debugPrint('ALLEZ_SCRIPT $line');

  Future<void> _set(LiveLevel level) async {
    try {
      await room.quality.setDataSaver(level);
      _log('saver ${level.name}');
    } on AllezException catch (e) {
      _log('saver ${level.name} failed: ${e.message}');
    }
  }

  /// Stop the script.
  Future<void> dispose() async {
    for (final t in _timers) {
      t.cancel();
    }
  }
}
