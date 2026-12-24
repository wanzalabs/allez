import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_capture.dart';

const LiveCamera back = LiveCamera(
  id: 'b1',
  label: 'Back camera',
  facing: LiveCameraFacing.back,
);

void main() {
  late FakeCapture capture;
  setUp(() => capture = FakeCapture());

  test('opens, shows the level, switches off and on, and closes', () async {
    final preview = await LivePreview.open(capture: capture);
    expect(preview.camera.value, capture.cameras.single.stream);
    capture.level!.value = 0.4;
    expect(preview.microphoneLevel.value, 0.4);

    final mic = capture.microphones.single;
    final level = capture.level!;
    await preview.setMicrophoneEnabled(enabled: false);
    expect(
      (mic.track.stopped, mic.disposed, level.disposed),
      (
        true,
        true,
        true,
      ),
    );
    expect(preview.microphoneLevel.value, 0);

    await preview.setCameraEnabled(enabled: false);
    expect(preview.camera.value, isNull);
    await preview.setCameraEnabled(enabled: true);
    expect(capture.cameras, hasLength(2));

    await preview.dispose();
    await preview.dispose(); // twice is fine
    expect(capture.cameras.last.stream.track.stopped, isTrue);
    await expectLater(
      preview.switchCamera(),
      throwsA(isA<MediaDeviceException>()),
    );
  });

  test('if the microphone is refused, the camera is closed again', () async {
    capture.noMicrophone = true;
    await expectLater(
      LivePreview.open(capture: capture),
      throwsA(isA<MediaDeviceException>()),
    );
    expect(capture.cameras.single.stream.track.stopped, isTrue);
  });

  test('switches between cameras, also while the camera is off', () async {
    final preview = await LivePreview.open(microphone: false, capture: capture);
    expect(preview.cameraFacesFront, isTrue);
    await preview.switchCamera();
    expect(preview.cameraFacesFront, isFalse);
    expect(capture.cameras.first.stream.track.stopped, isTrue);

    await preview.setCameraEnabled(enabled: false);
    await preview.switchCamera(back);
    expect(capture.cameras, hasLength(2));
    await preview.setCameraEnabled(enabled: true);
    expect(capture.cameras.last.options.deviceId, 'b1');
    await preview.dispose();
  });

  test('a camera that does not open leaves the old one on', () async {
    final preview = await LivePreview.open(microphone: false, capture: capture);
    capture.broken = (o) => o.deviceId == 'b1';
    await expectLater(
      preview.switchCamera(back),
      throwsA(isA<MediaDeviceException>()),
    );
    expect(preview.camera.value, capture.cameras.last.stream);
    expect(preview.cameraFacesFront, isTrue);

    capture.broken = (_) => true;
    await expectLater(
      preview.switchCamera(back),
      throwsA(isA<MediaDeviceException>()),
    );
    expect(preview.camera.value, isNull);
    await preview.dispose();
  });
}
