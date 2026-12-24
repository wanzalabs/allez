import 'package:allez/allez.dart';
import 'package:allez/src/platform/background_publishing.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_capture.dart';
import '../support/fake_server.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('allez/background-room');
  late List<String> calls;
  late FakeServer server;

  setUp(() {
    calls = [];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
          calls.add(call.method);
          return null;
        });
    server = FakeServer();
    final join = server.joinReply();
    (join['self'] as Map)['caps'] = ['subscribe', 'publish:video'];
    server.handler = (env) => switch (env['t']) {
      'room.join' => [Reply('ok', join)],
      'test.push' => [
        Push('room.kicked', {'reason': 'spam'}),
        Drop(),
      ],
      _ => null,
    };
  });

  Future<LiveRoom> room(FakeCapture capture) => LiveRoom.connect(
    url: Uri.parse('ws://test'),
    tokenProvider: () async => 'not.a.jwt',
    connector: server.connect,
    mediaEngine: (_) => FakeMedia(),
    capture: capture,
    background: BackgroundPublishing(
      title: 'T',
      text: 'X',
      channel: channel,
      android: true,
    ),
  );

  test('publishing starts the service; leaving stops it', () async {
    final r = await room(FakeCapture());
    await r.local.publishCamera();
    await until(() => calls.contains('start'));
    await r.disconnect();
    expect(calls, ['start', 'stop']);
  });

  test('a kick stops the service and releases the camera', () async {
    final capture = FakeCapture();
    final r = await room(capture);
    await r.local.publishCamera();
    await until(() => calls.contains('start'));
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
    await until(() => calls.contains('stop'));
    expect(r.local.publishedSources.value, isEmpty);
    expect(r.local.camera.value, isNull, reason: 'capture released');
    await r.disconnect();
  });
}
