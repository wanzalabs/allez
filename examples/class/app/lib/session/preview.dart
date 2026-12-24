import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:live_class/session/devices.dart';
import 'package:allez/allez.dart';

/// The camera and microphone before going live.
class Preview extends ChangeNotifier {
  Preview(this.devices, {this.microphone = true}) {
    unawaited(_open());
  }

  final Devices devices;

  /// Whether the microphone starts on.
  final bool microphone;

  /// Null until the devices are open.
  LivePreview? live;

  /// The person said no to the camera or the microphone.
  bool denied = false;

  var _disposed = false;

  bool get cameraOn => live?.camera.value != null;

  bool get microphoneOn => live?.microphone.value != null;

  Future<void> _open() async {
    await devices.load(); // a phone without a front camera uses its other one
    final opened = await LivePreview.open(
      camera: false,
      microphone: false,
      options: devices.options,
    );
    if (_disposed) return opened.dispose();
    live = opened;
    await setCamera(on: true);
    if (microphone) await setMicrophone(on: true);
    await devices.load(); // some phones list headsets only now
  }

  Future<void> setCamera({required bool on}) =>
      _attempt((p) => p.setCameraEnabled(enabled: on));

  Future<void> setMicrophone({required bool on}) =>
      _attempt((p) => p.setMicrophoneEnabled(enabled: on));

  Future<void> useCamera(LiveCamera camera) => _attempt((p) async {
    await p.switchCamera(camera);
    devices.useCamera(camera);
  });

  Future<void> useMicrophone(LiveMicrophone microphone) => _attempt((p) async {
    await p.selectMicrophone(microphone);
    devices.useMicrophone(microphone);
  });

  Future<void> _attempt(Future<void> Function(LivePreview p) change) async {
    final p = live;
    if (p == null || _disposed) return;
    try {
      await change(p);
    } on MediaDeviceException catch (e) {
      denied = denied || e.denied;
    }
    if (!_disposed) notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(live?.dispose());
    super.dispose();
  }
}
