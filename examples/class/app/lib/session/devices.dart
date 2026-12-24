import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';

/// The phone's cameras and microphones, and which are chosen.
class Devices extends ChangeNotifier {
  Devices({bool frontFacing = true})
    : _options = CameraOptions(frontFacing: frontFacing) {
    _changes = LiveDevices.changes.listen((_) => unawaited(load()));
    unawaited(load());
  }

  late final StreamSubscription<void> _changes;
  var _disposed = false;
  CameraOptions _options;

  List<LiveCamera> cameras = const [];
  List<LiveMicrophone> microphones = const [];
  LiveMicrophone? _microphone;

  /// The chosen camera, to open it with.
  CameraOptions get options => _options;

  LiveCamera? get camera =>
      cameras.where((c) => c.id == _options.deviceId).firstOrNull ??
      cameras
          .where(
            (c) => (c.facing == LiveCameraFacing.front) == _options.frontFacing,
          )
          .firstOrNull;

  /// The chosen microphone; without a choice, the first.
  LiveMicrophone? get microphone =>
      microphones.contains(_microphone) ? _microphone : microphones.firstOrNull;

  /// The microphone the person picked; null while they didn't.
  LiveMicrophone? get pickedMicrophone =>
      microphones.contains(_microphone) ? _microphone : null;

  /// What to call [camera] on a button.
  String nameOf(LiveCamera camera) {
    final same = cameras.where((c) => c.facing == camera.facing).toList();
    final name = switch (camera.facing) {
      LiveCameraFacing.front => 'Front camera',
      LiveCameraFacing.back => 'Back camera',
      LiveCameraFacing.external => camera.label,
    };
    return same.length > 1 && camera.facing != LiveCameraFacing.external
        ? '$name ${same.indexOf(camera) + 1}'
        : name;
  }

  Future<void> load() async {
    try {
      final (c, m) = await (
        LiveDevices.cameras(),
        LiveDevices.microphones(),
      ).wait;
      if (_disposed) return;
      cameras = c;
      microphones = m;
      // A phone with one camera has no choice to make.
      if (camera == null && c.isNotEmpty) _options = _options.use(c.first);
      notifyListeners();
    } on Exception {
      // The names are missing then; the defaults still work.
    }
  }

  void useCamera(LiveCamera camera) {
    _options = _options.use(camera);
    notifyListeners();
  }

  void useMicrophone(LiveMicrophone microphone) {
    _microphone = microphone;
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(_changes.cancel());
    super.dispose();
  }
}
