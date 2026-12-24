import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/media/devices.dart';
import 'package:allez/src/media/frame_orientation.dart';
import 'package:allez/src/media/mic_level.dart';
import 'package:allez/src/util/logger.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Camera capture settings.
final class CameraOptions {
  /// Creates options. Defaults: 1280x720 at 30 fps, front camera.
  const CameraOptions({
    this.width = 1280,
    this.height = 720,
    this.fps = 30,
    this.frontFacing = true,
    this.deviceId,
  });

  /// Capture width (landscape-native; devices rotate).
  final int width;

  /// Capture height.
  final int height;

  /// Frames per second.
  final int fps;

  /// Front (selfie) camera.
  final bool frontFacing;

  /// One camera in particular (`LiveCamera.id`). [use] sets it together
  /// with [frontFacing].
  final String? deviceId;

  /// The same settings with [camera].
  CameraOptions use(LiveCamera camera) =>
      _with(camera.facing == LiveCameraFacing.front, camera.id);

  /// The same settings with the camera on the other side of the phone.
  CameraOptions get flipped => _with(!frontFacing, null);

  CameraOptions _with(bool front, String? id) => CameraOptions(
    width: width,
    height: height,
    fps: fps,
    frontFacing: front,
    deviceId: id,
  );
}

/// A camera after switching: the new one, or the old one again with the
/// `error` that made it so.
typedef SwitchedCamera = ({
  MediaStream stream,
  CameraOptions options,
  AllezException? error,
});

/// Opens the device camera and microphone. Keeps permission and device
/// errors inside the SDK's exception types. (Not final: tests substitute
/// it.)
class CaptureService {
  /// Open the camera as a local stream.
  Future<MediaStream> openCamera(CameraOptions o) => _open({
    'audio': false,
    'video': {
      if (o.deviceId case final id?)
        'deviceId': id
      else
        'facingMode': o.frontFacing ? 'user' : 'environment',
      'width': {'ideal': o.width},
      'height': {'ideal': o.height},
      'frameRate': {'ideal': o.fps},
    },
  });

  /// Open the microphone as a local stream.
  Future<MediaStream> openMicrophone() =>
      _open({'audio': true, 'video': false});

  /// Go from [stream], opened with [from], to a camera with [to]. The old
  /// one is stopped first: a phone may refuse to open two at once. If the
  /// new one can't be opened the old one is opened again; throws if that
  /// fails too.
  Future<SwitchedCamera> switchCamera(
    MediaStream stream, {
    required CameraOptions from,
    required CameraOptions to,
  }) async {
    for (final t in stream.getVideoTracks()) {
      await t.stop();
    }
    try {
      return (stream: await openCamera(to), options: to, error: null);
    } on AllezException catch (e) {
      Log.w('switching camera failed; going back', e);
      return (stream: await openCamera(from), options: from, error: e);
    }
  }

  /// Record from [microphone] from now on, also what is open already.
  Future<void> selectMicrophone(LiveMicrophone microphone) async {
    try {
      await Helper.selectAudioInput(microphone.id);
    } on Object catch (e) {
      throw MediaDeviceException('cannot use ${microphone.label}: $e');
    }
  }

  /// Watch which way up the pictures of [camera] are.
  FrameOrientation watchOrientation(MediaStream camera) =>
      RendererFrameOrientation(camera);

  /// Measure how loud [microphone] is.
  MicLevel watchLevel(MediaStream microphone) => StatsMicLevel(microphone);

  Future<MediaStream> _open(Map<String, dynamic> constraints) async {
    try {
      return await navigator.mediaDevices.getUserMedia(constraints);
    } on Object catch (e) {
      throw MediaDeviceException(
        'cannot open media device: $e',
        denied: '$e'.contains('NotAllowedError'),
      );
    }
  }
}
