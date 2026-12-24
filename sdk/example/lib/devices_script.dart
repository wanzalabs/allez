import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';

/// Scripted device scenario (`ALLEZ_SCRIPT=devices`) for a host: list
/// the devices, open a preview and read the microphone level, publish the
/// preview, then switch the camera every 8 s.
final class DevicesScript {
  /// Starts the script for [room].
  DevicesScript(this.room) {
    _changes = LiveDevices.changes.listen((_) => _log('devices changed'));
    unawaited(_run());
  }

  /// The room.
  final LiveRoom room;
  late final StreamSubscription<void> _changes;
  Timer? _switching;

  void _log(String line) => debugPrint('ALLEZ_SCRIPT $line');

  Future<void> _run() async {
    _log('cameras ${await LiveDevices.cameras()}');
    final LivePreview preview;
    try {
      preview = await LivePreview.open(
        options: const CameraOptions(frontFacing: false),
      );
    } on MediaDeviceException catch (e) {
      _log('no preview (denied: ${e.denied}): $e');
      return;
    }
    _log('microphones ${await LiveDevices.microphones()}');
    var readings = 0;
    var highest = 0.0;
    void onLevel() {
      readings++;
      if (preview.microphoneLevel.value > highest) {
        highest = preview.microphoneLevel.value;
      }
    }

    preview.microphoneLevel.addListener(onLevel);
    await Future<void>.delayed(const Duration(seconds: 5));
    preview.microphoneLevel.removeListener(onLevel);
    _log('microphone level: $readings changes, highest $highest');
    await room.local.publishPreview(preview);
    _log('published ${room.local.publishedTrackIds}');
    _switching = Timer.periodic(const Duration(seconds: 8), (_) async {
      final watch = Stopwatch()..start();
      try {
        await room.local.switchCamera();
        final side = room.local.cameraFacesFront ? 'front' : 'back';
        _log('switched to $side in ${watch.elapsedMilliseconds} ms');
      } on AllezException catch (e) {
        _log('switching failed: $e');
      }
    });
  }

  /// Stop the script.
  Future<void> dispose() async {
    _switching?.cancel();
    await _changes.cancel();
  }
}
