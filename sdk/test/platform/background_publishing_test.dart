import 'package:allez/src/platform/background_publishing.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('allez/background-test');
  late List<MethodCall> calls;

  setUp(() {
    calls = [];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
          calls.add(call);
          return null;
        });
  });

  BackgroundPublishing service({bool android = true, bool enabled = true}) =>
      BackgroundPublishing(
        title: 'T',
        text: 'X',
        enabled: enabled,
        channel: channel,
        android: android,
      );

  test('starts with the published types, restarts on change, stops', () async {
    final s = service();
    await s.update(camera: true, microphone: false);
    await s.update(camera: true, microphone: false);
    expect(calls.map((c) => c.method), ['start'], reason: 'unchanged: once');
    expect(calls.single.arguments, {
      'camera': true,
      'microphone': false,
      'title': 'T',
      'text': 'X',
    });
    await s.update(camera: true, microphone: true);
    expect((calls.last.arguments as Map)['microphone'], isTrue);
    await s.update(camera: false, microphone: false);
    expect(calls.last.method, 'stop');
    expect(s.running, isFalse);
    await s.stop();
    expect(calls, hasLength(3), reason: 'stopping twice sends once');
  });

  test('does nothing off Android or when disabled', () async {
    await service(android: false).update(camera: true, microphone: true);
    await service(enabled: false).update(camera: true, microphone: true);
    expect(calls, isEmpty);
  });
}
