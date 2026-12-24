import 'dart:async';

import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_capture.dart';
import '../support/fake_server.dart';

void main() {
  late FakeServer server;
  late FakeCapture capture;
  late List<FakeMedia> engines;
  late LiveRoom room;

  setUp(() async {
    server = FakeServer();
    capture = FakeCapture();
    engines = [];
    final join = server.joinReply();
    (join['self'] as Map)['caps'] = [
      'subscribe',
      'publish:video',
      'publish:audio',
    ];
    server.handler = (env) => switch (env['t']) {
      'room.join' => [Reply('ok', join)],
      'media.unpublish' || 'media.set_orientation' => [Reply('ok', {})],
      _ => null,
    };
    room = await connectTo(server, engines: engines, capture: capture);
  });
  tearDown(() => room.disconnect());

  List<Object?> orientations() => [
    for (final m in server.of('media.set_orientation'))
      FakeServer.payload(m)['orientation'],
  ];

  test('viewers keep the track; only the picture is replaced', () async {
    await room.local.publishCamera();
    final first = capture.cameras.single.stream;
    await room.local.switchCamera();
    final second = capture.cameras.last.stream;
    expect(engines.single.published, hasLength(1));
    expect(engines.single.replaced.single.track, second.track);
    expect((first.track.stopped, first.disposed), (true, true));
    expect(room.local.camera.value, second);
    expect(room.local.cameraFacesFront, isFalse);
  });

  test('two quick taps: one after the other, back at the start', () async {
    await room.local.publishCamera();
    await Future.wait([room.local.switchCamera(), room.local.switchCamera()]);
    expect(capture.cameras.map((c) => c.options.frontFacing), [
      true,
      false,
      true,
    ]);
    expect(
      capture.cameras.map((c) => c.stream.track.stopped),
      [true, true, false],
    );
  });

  test('a camera that does not open: the old one goes on', () async {
    await room.local.publishCamera();
    capture.broken = (o) => !o.frontFacing;
    await expectLater(
      room.local.switchCamera(),
      throwsA(isA<MediaDeviceException>()),
    );
    expect(engines.single.replaced, hasLength(1));
    expect(room.local.camera.value, capture.cameras.last.stream);
    expect(room.local.cameraFacesFront, isTrue);
    expect(room.local.cameraEnabled, isTrue);
  });

  test('stopped while switching: the new camera is closed', () async {
    await room.local.publishCamera();
    final gate = Completer<void>();
    capture.beforeOpen = () => gate.future;
    final switching = room.local.switchCamera();
    await room.local.stopCamera();
    gate.complete();
    await switching;
    expect(capture.cameras.last.stream.track.stopped, isTrue);
    expect(room.local.camera.value, isNull);
    expect(engines.single.replaced, isEmpty);
  });

  test('the orientation is sent once per turn, and with a republish', () async {
    await room.local.publishCamera();
    expect(orientations(), isEmpty);
    capture.orientation!.value = false;
    capture.orientation!.value = true;
    await until(() => orientations().length == 2);
    expect(orientations(), ['portrait', 'landscape']);

    server.conns.last.drop();
    await until(() => engines.length == 2 && engines.last.published.isNotEmpty);
    expect(engines.last.publishedLandscape, [true]);
    expect(orientations(), hasLength(2));
  });

  test('a preview is published as it is, without reopening', () async {
    final preview = await LivePreview.open(capture: capture);
    await preview.switchCamera();
    await room.local.publishPreview(preview);
    expect(engines.single.published.map((p) => p.source), [
      'camera',
      'microphone',
    ]);
    expect((capture.cameras.length, capture.microphones.length), (2, 1));
    expect(capture.cameras.last.stream.track.stopped, isFalse);
    expect(capture.level!.disposed, isTrue);
    expect(room.local.cameraFacesFront, isFalse);
    await preview.dispose(); // harmless: the room has them now
    expect(capture.cameras.last.stream.track.stopped, isFalse);
  });

  test('the chosen microphone reaches the device', () async {
    await room.local.selectMicrophone(
      const LiveMicrophone(id: 'pods', label: 'AirPods'),
    );
    expect(capture.selected, ['pods']);
  });
}
