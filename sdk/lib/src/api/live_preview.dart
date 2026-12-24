import 'dart:async';

import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/media/capture.dart';
import 'package:allez/src/media/devices.dart';
import 'package:allez/src/media/mic_level.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Your camera and microphone before you join: see yourself, check the
/// microphone, choose devices. Nothing is sent. Hand it to the room with
/// `room.local.publishPreview(preview)`, or [dispose] it.
///
/// ```dart
/// final preview = await LivePreview.open();
/// // LiveVideoView(preview.camera.value!, mirror: preview.cameraFacesFront)
/// final room = await LiveRoom.connect(url: url, tokenProvider: fetchToken);
/// await room.local.publishPreview(preview);
/// ```
final class LivePreview {
  LivePreview._(this._capture, this._options);

  final CaptureService _capture;
  CameraOptions _options;
  final _camera = ValueNotifier<MediaStream?>(null);
  final _microphone = ValueNotifier<MediaStream?>(null);
  final _level = ValueNotifier<double>(0);
  MicLevel? _meter;
  var _closed = false;
  Future<void> _last = Future.value();

  /// Open the camera, the microphone or both. Throws
  /// [MediaDeviceException] if one can't be opened, for example because
  /// the person said no.
  static Future<LivePreview> open({
    bool camera = true,
    bool microphone = true,
    CameraOptions options = const CameraOptions(),
    @visibleForTesting CaptureService? capture,
  }) async {
    final preview = LivePreview._(capture ?? CaptureService(), options);
    try {
      if (camera) await preview.setCameraEnabled(enabled: true);
      if (microphone) await preview.setMicrophoneEnabled(enabled: true);
      return preview;
    } on Object {
      await preview.dispose();
      rethrow;
    }
  }

  /// Your picture, for `LiveVideoView`; null while the camera is off.
  ValueListenable<MediaStream?> get camera => _camera;

  /// The open microphone; null while it is off.
  ValueListenable<MediaStream?> get microphone => _microphone;

  /// How loud the microphone is, from 0 to 1, ten times a second.
  ValueListenable<double> get microphoneLevel => _level;

  /// Whether [camera] is the front camera, which people expect mirrored.
  bool get cameraFacesFront => _options.frontFacing;

  /// The camera settings now, with the camera that was chosen.
  CameraOptions get options => _options;

  /// Open or close the camera.
  Future<void> setCameraEnabled({required bool enabled}) => _then(() async {
    final now = _camera.value;
    if (enabled == (now != null)) return;
    if (enabled) {
      _camera.value = await _capture.openCamera(_options);
    } else {
      _camera.value = null;
      await _close(now!);
    }
  });

  /// Open or close the microphone.
  Future<void> setMicrophoneEnabled({required bool enabled}) => _then(() async {
    final now = _microphone.value;
    if (enabled == (now != null)) return;
    if (enabled) {
      final stream = await _capture.openMicrophone();
      _microphone.value = stream;
      _meter = _capture.watchLevel(stream)..addListener(_onLevel);
    } else {
      _microphone.value = null;
      await _stopMeter();
      await _close(now!);
    }
  });

  /// Use the camera [to], or the one on the other side of the phone.
  Future<void> switchCamera([LiveCamera? to]) => _then(() async {
    final next = to == null ? _options.flipped : _options.use(to);
    final now = _camera.value;
    if (now == null) {
      _options = next;
      return;
    }
    final SwitchedCamera switched;
    try {
      switched = await _capture.switchCamera(now, from: _options, to: next);
    } on Object {
      _camera.value = null;
      await now.dispose();
      rethrow;
    }
    _options = switched.options;
    _camera.value = switched.stream;
    await now.dispose();
    if (switched.error case final e?) throw e;
  });

  /// Record from [microphone] from now on, in the room too.
  Future<void> selectMicrophone(LiveMicrophone microphone) =>
      _then(() => _capture.selectMicrophone(microphone));

  /// Close everything. Not needed after `publishPreview`.
  Future<void> dispose() async {
    if (_closed) return;
    final (:camera, :microphone, options: _) = await take();
    if (camera != null) await _close(camera);
    if (microphone != null) await _close(microphone);
  }

  /// Give up what is open to the caller, and close the preview.
  @internal
  Future<
    ({MediaStream? camera, MediaStream? microphone, CameraOptions options})
  >
  take() async {
    if (_closed) throw const MediaDeviceException('the preview is closed');
    _closed = true;
    await _last;
    final open = (
      camera: _camera.value,
      microphone: _microphone.value,
      options: _options,
    );
    await _stopMeter();
    _camera.value = null;
    _microphone.value = null;
    return open;
  }

  /// One change at a time: people tap fast, and a camera opens slowly.
  Future<void> _then(Future<void> Function() change) {
    if (_closed) {
      return Future.error(
        const MediaDeviceException('the preview is closed'),
      );
    }
    final done = _last.then((_) => change());
    _last = done.catchError((_) {});
    return done;
  }

  void _onLevel() => _level.value = _meter?.value ?? 0;

  Future<void> _stopMeter() async {
    final meter = _meter;
    _meter = null;
    meter?.removeListener(_onLevel);
    _level.value = 0;
    await meter?.dispose();
  }

  Future<void> _close(MediaStream stream) async {
    for (final t in [...stream.getVideoTracks(), ...stream.getAudioTracks()]) {
      await t.stop();
    }
    await stream.dispose();
  }
}
