import 'dart:async';

import 'package:allez/src/api/publication.dart';
import 'package:allez/src/media/capture.dart';
import 'package:allez/src/media/frame_orientation.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/util/logger.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Tells the server which way up our camera's pictures are, whenever that
/// changes: viewers lay out the picture by it. Internal.
final class OrientationReporter {
  /// Creates a reporter for the publication that [_camera] returns.
  OrientationReporter(this._capture, this._signal, this._camera);

  final CaptureService _capture;
  final SignalClient? Function() _signal;
  final Publication? Function() _camera;
  FrameOrientation? _watched;

  /// `true` = landscape; null = not known yet.
  bool? get landscape => _watched?.value;

  /// Watch [stream] from now on.
  void watch(MediaStream stream) {
    stop();
    _watched = _capture.watchOrientation(stream)..addListener(report);
    report();
  }

  /// Stop watching.
  void stop() {
    unawaited(_watched?.dispose());
    _watched = null;
  }

  /// Send the orientation if the server doesn't have it.
  void report() {
    final now = landscape;
    final signal = _signal();
    final p = _camera();
    if (now == null || signal == null || p == null) return;
    if (p.sentLandscape == now) return;
    p.sentLandscape = now;
    unawaited(_send(signal, p.trackId, landscape: now));
  }

  Future<void> _send(
    SignalClient signal,
    String trackId, {
    required bool landscape,
  }) async {
    try {
      await signal.request<wire.Empty>(wire.MessageTypes.mediaSetOrientation, {
        'track_id': trackId,
        'orientation': landscape ? 'landscape' : 'portrait',
      });
    } on Object catch (e) {
      Log.w('sending the orientation failed', e);
    }
  }
}
