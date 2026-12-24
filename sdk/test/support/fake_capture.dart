import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/media/capture.dart';
import 'package:allez/src/media/devices.dart';
import 'package:allez/src/media/frame_orientation.dart';
import 'package:allez/src/media/mic_level.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// A capture track that only records what the SDK does to it.
class FakeTrack implements MediaStreamTrack {
  FakeTrack([this.id = 'fake-track']);

  @override
  final String id;

  @override
  bool enabled = true;

  /// Whether `stop()` was called.
  bool stopped = false;

  @override
  Future<void> stop() async => stopped = true;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// A stream holding one [FakeTrack].
class FakeStream implements MediaStream {
  FakeStream(this.track);

  final FakeTrack track;

  /// Whether `dispose()` was called.
  bool disposed = false;

  @override
  String get id => 'fake-stream';

  @override
  String get ownerTag => 'local';

  @override
  List<MediaStreamTrack> getVideoTracks() => [track];

  @override
  List<MediaStreamTrack> getAudioTracks() => [track];

  @override
  Future<void> dispose() async => disposed = true;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// An orientation or a level that the test sets.
class FakeOrientation extends ValueNotifier<bool?> implements FrameOrientation {
  FakeOrientation() : super(null);

  @override
  Future<void> dispose() async => super.dispose();
}

/// See [FakeOrientation].
class FakeLevel extends ValueNotifier<double> implements MicLevel {
  FakeLevel() : super(0);

  bool disposed = false;

  @override
  Future<void> dispose() async {
    disposed = true;
    super.dispose();
  }
}

/// Capture without devices.
class FakeCapture extends CaptureService {
  /// Every camera opened, in order.
  final cameras = <({CameraOptions options, FakeStream stream})>[];

  /// Every microphone opened, in order.
  final microphones = <FakeStream>[];

  /// Microphone ids chosen, in order.
  final selected = <String>[];

  /// Which cameras don't open.
  bool Function(CameraOptions o) broken = (_) => false;

  /// Whether the microphone doesn't open.
  bool noMicrophone = false;

  /// Waited for before a camera opens.
  Future<void> Function()? beforeOpen;

  /// The latest orientation and level watched.
  FakeOrientation? orientation;
  FakeLevel? level;

  @override
  Future<MediaStream> openCamera(CameraOptions o) async {
    await beforeOpen?.call();
    if (broken(o)) throw const MediaDeviceException('no camera');
    final stream = FakeStream(FakeTrack());
    cameras.add((options: o, stream: stream));
    return stream;
  }

  @override
  Future<MediaStream> openMicrophone() async {
    if (noMicrophone) throw const MediaDeviceException('no microphone');
    final stream = FakeStream(FakeTrack());
    microphones.add(stream);
    return stream;
  }

  @override
  Future<void> selectMicrophone(LiveMicrophone microphone) async =>
      selected.add(microphone.id);

  @override
  FrameOrientation watchOrientation(MediaStream camera) =>
      orientation = FakeOrientation();

  @override
  MicLevel watchLevel(MediaStream microphone) => level = FakeLevel();
}
