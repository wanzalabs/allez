import 'dart:async';

import 'package:allez/src/util/logger.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Which way up a camera's pictures are: `true` = landscape, null = not
/// known yet. It follows the phone being turned.
abstract interface class FrameOrientation implements ValueListenable<bool?> {
  /// Stop watching.
  Future<void> dispose();
}

/// Reads it from the pictures themselves, with a renderer that is never
/// shown. The screen's orientation isn't enough: on iOS the camera follows
/// how the phone is held, also when the app is locked to portrait.
final class RendererFrameOrientation extends ValueNotifier<bool?>
    implements FrameOrientation {
  /// Watches [stream].
  RendererFrameOrientation(MediaStream stream) : super(null) {
    _start(stream);
  }

  /// Android reports a turn as a new size and a new rotation, one after the
  /// other: in between they don't belong together.
  static const _settle = Duration(milliseconds: 200);

  final _renderer = RTCVideoRenderer();
  Timer? _settling;
  late final Future<void> _started;
  var _disposed = false;

  void _start(MediaStream stream) {
    _started = () async {
      try {
        await _renderer.initialize();
        if (_disposed) return;
        _renderer
          ..onResize = _changed
          ..srcObject = stream;
      } on Object catch (e) {
        Log.w('cannot watch the camera orientation', e);
      }
    }();
  }

  void _changed() {
    _settling?.cancel();
    if (!_disposed) _settling = Timer(_settle, _read);
  }

  void _read() {
    if (_disposed) return;
    final v = _renderer.value;
    if (v.width == 0 || v.height == 0 || v.width == v.height) return;
    final sideways = v.rotation % 180 != 0;
    value = (v.width > v.height) != sideways;
  }

  @override
  Future<void> dispose() async {
    if (_disposed) return;
    _disposed = true;
    _settling?.cancel();
    super.dispose();
    await _started;
    try {
      _renderer
        ..onResize = null
        ..srcObject = null;
      await _renderer.dispose();
    } on Object catch (e) {
      Log.w('closing the orientation watcher failed', e);
    }
  }
}
