import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/util/logger.dart';
import 'package:flutter/foundation.dart';

/// Your quality level, chosen by the server from your connection, and the data
/// saver.
final class RoomQuality {
  /// Created by `LiveRoom`.
  RoomQuality(this._port);

  final RoomPort _port;
  final _level = ValueNotifier<LiveLevel>(LiveLevel.l0);
  LiveLevel _saver = LiveLevel.l0;

  /// The level you are at now. Starts at [LiveLevel.l0], and again after
  /// each reconnect.
  ValueListenable<LiveLevel> get level => _level;

  /// The data saver's setting: the best level allowed.
  LiveLevel get dataSaver => _saver;

  /// Never use more than [best] allows ([LiveLevel.l0] = off). Applies at
  /// once, and again after reconnects.
  Future<void> setDataSaver(LiveLevel best) async {
    _saver = best;
    await _send();
  }

  Future<void> _send() {
    final signal = _port.signal ?? (throw const NotConnectedException());
    return signal.request<wire.Empty>(wire.MessageTypes.mediaSetDataSaver, {
      'max_level': _saver.index,
    });
  }

  /// `subscription.level` arrived; returns the new level if it changed.
  LiveLevel? onLevel(int level) {
    final next = LiveLevel.values[level.clamp(0, LiveLevel.values.length - 1)];
    if (next == _level.value) return null;
    _level.value = next;
    return next;
  }

  /// A (re)join: the server starts over at L0; reapply the data saver.
  Future<void> onJoined() async {
    _level.value = LiveLevel.l0;
    if (_saver == LiveLevel.l0) return;
    try {
      await _send();
    } on AllezException catch (e) {
      Log.w('reapplying the data saver failed', e);
    }
  }

  /// Release the listenable.
  void dispose() => _level.dispose();
}
