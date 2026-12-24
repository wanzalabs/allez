import 'dart:async';

import 'package:allez/src/util/logger.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// How loud a microphone is right now, from 0 (silence) to 1.
abstract interface class MicLevel implements ValueListenable<double> {
  /// Stop measuring.
  Future<void> dispose();
}

/// Reads the level WebRTC measures. It only measures a microphone that an
/// open connection sends, so this makes one between two ends inside the
/// app. The receiving end is muted, and nothing leaves the phone.
final class StatsMicLevel extends ValueNotifier<double> implements MicLevel {
  /// Measures [stream].
  StatsMicLevel(MediaStream stream) : super(0) {
    _started = _start(stream);
  }

  static const _every = Duration(milliseconds: 100);

  final _ends = <RTCPeerConnection>[];
  final _described = Completer<void>();
  late final Future<void> _started;
  Timer? _timer;
  var _disposed = false;
  var _reading = false;

  Future<void> _start(MediaStream stream) async {
    try {
      final from = await createPeerConnection({});
      _ends.add(from);
      final to = await createPeerConnection({});
      _ends.add(to);
      from.onIceCandidate = (c) => unawaited(_pass(c, to));
      to
        ..onIceCandidate = ((c) => unawaited(_pass(c, from)))
        ..onTrack = (e) => e.track.enabled = false;
      final sender = await from.addTrack(
        stream.getAudioTracks().first,
        stream,
      );
      final offer = await from.createOffer();
      await from.setLocalDescription(offer);
      await to.setRemoteDescription(offer);
      final answer = await to.createAnswer();
      await to.setLocalDescription(answer);
      await from.setRemoteDescription(answer);
      _described.complete();
      if (!_disposed) _timer = Timer.periodic(_every, (_) => _read(sender));
    } on Object catch (e) {
      Log.w('cannot measure the microphone', e);
    }
  }

  /// Tell the other end where to reach this one. Candidates can come before
  /// the end knows who is calling, so they wait for that.
  Future<void> _pass(RTCIceCandidate candidate, RTCPeerConnection to) async {
    await _described.future;
    if (_disposed || candidate.candidate == null) return;
    try {
      await to.addCandidate(candidate);
    } on Object catch (e) {
      Log.w('cannot measure the microphone', e);
    }
  }

  Future<void> _read(RTCRtpSender sender) async {
    if (_reading) return;
    _reading = true;
    try {
      for (final r in await sender.getStats()) {
        if (r.type != 'media-source') continue;
        final level = r.values['audioLevel'];
        if (level is num && !_disposed) value = level.toDouble().clamp(0, 1);
      }
    } on Object catch (_) {
      // Closing.
    } finally {
      _reading = false;
    }
  }

  @override
  Future<void> dispose() async {
    if (_disposed) return;
    _disposed = true;
    _timer?.cancel();
    super.dispose();
    await _started;
    _timer?.cancel();
    for (final end in _ends) {
      await end.close();
      await end.dispose();
    }
  }
}
