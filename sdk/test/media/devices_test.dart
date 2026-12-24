import 'package:allez/src/media/devices.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  group("Android's camera ids", () {
    TestWidgetsFlutterBinding.ensureInitialized();
    const channel = MethodChannel('allez/devices');
    const old = 'Camera 0, Facing back, Orientation 90';

    Future<List<LiveCamera>> cameras(Object? answer) async {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, (_) async => answer);
      final found = await androidCameras(
        android: true,
        sources: () async => [
          {
            'kind': 'videoinput',
            'deviceId': '0',
            'facing': 'back',
            'label': old,
          },
        ],
      );
      return camerasFrom(found!);
    }

    test("are the system's, not the position in the list", () async {
      final found = await cameras([
        for (final (id, facing) in [('1', 'front'), ('10', 'back')])
          {
            'kind': 'videoinput',
            'deviceId': id,
            'facing': facing,
            'label': '',
          },
      ]);
      expect(found.map((c) => (c.id, c.label)), [
        ('1', 'Front camera'),
        ('10', 'Back camera'),
      ]);
    });

    test('are the names on phones with the old camera API', () async {
      final [camera] = await cameras(null);
      expect((camera.id, camera.label), (old, 'Back camera'));
    });

    test('are not asked for on iOS', () async {
      expect(await androidCameras(android: false), isNull);
    });
  });

  test('Android cameras get plain names, numbered when there are more', () {
    Map<Object?, Object?> camera(int i, String facing) => {
      'kind': 'videoinput',
      'deviceId': '$i',
      'facing': facing,
      'label': 'Camera $i, Facing $facing, Orientation 90',
    };
    final found = camerasFrom([
      camera(0, 'back'),
      camera(1, 'front'),
      camera(2, 'back'),
      {'kind': 'audioinput', 'deviceId': 'mic', 'label': 'x'},
    ]);
    expect(found.map((c) => (c.id, c.label, c.facing)), [
      ('0', 'Back camera', LiveCameraFacing.back),
      ('1', 'Front camera', LiveCameraFacing.front),
      ('2', 'Back camera 2', LiveCameraFacing.back),
    ]);
  });

  test("a camera's own name is kept; unknown facing is external", () {
    final [camera] = camerasFrom([
      {
        'kind': 'videoinput',
        'deviceId': 'usb',
        'facing': 'unspecified',
        'label': 'Studio Cam',
      },
    ]);
    expect(camera.label, 'Studio Cam');
    expect(camera.facing, LiveCameraFacing.external);
  });

  test("the phone's own microphones are one", () {
    final found = microphonesFrom([
      for (final (id, label) in [
        ('a', 'Built-in Microphone (bottom)'),
        ('b', 'Built-in Microphone (back)'),
        ('c', 'AirPods Pro'),
      ])
        {'kind': 'audioinput', 'deviceId': id, 'label': label},
    ]);
    expect(found.map((m) => (m.id, m.label)), [
      ('a', 'Phone microphone'),
      ('c', 'AirPods Pro'),
    ]);
  });
}
