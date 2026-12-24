import 'dart:async';

import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/util/logger.dart';

/// Sends `stats.report` while joined: what WebRTC measures on
/// this device, for the server's session inspector. Not acknowledged.
final class StatsReporter {
  /// Created by `LiveRoom`, with a getter for the current quality level.
  StatsReporter(this._port, this._level, this._interval);

  final RoomPort _port;
  final int Function() _level;
  final Duration _interval;
  Timer? _timer;
  bool _busy = false;

  /// (Re)start after a join; off when the interval is zero.
  void start() {
    _timer?.cancel();
    if (_interval > Duration.zero) {
      _timer = Timer.periodic(_interval, (_) => unawaited(send()));
    }
  }

  /// Stop (closed or left).
  void stop() {
    _timer?.cancel();
    _timer = null;
  }

  /// One report now.
  Future<void> send() async {
    final media = _port.media;
    final signal = _port.signal;
    if (_busy || media == null || signal == null || signal.isClosed) return;
    _busy = true;
    try {
      final report = await media.statsReport();
      report['level'] = _level();
      signal.notify(wire.MessageTypes.statsReport, report);
    } on Object catch (e) {
      Log.d('stats.report skipped: $e');
    } finally {
      _busy = false;
    }
  }
}
