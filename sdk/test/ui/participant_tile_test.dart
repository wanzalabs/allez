import 'package:allez/allez.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_capture.dart';
import '../support/fake_server.dart';

void main() {
  testWidgets('your front camera is mirrored, your back camera is not', (
    tester,
  ) async {
    // flutter_webrtc's renderer talks to the platform; answer it.
    final messenger = tester.binding.defaultBinaryMessenger
      ..setMockMethodCallHandler(
        const MethodChannel('FlutterWebRTC.Method'),
        (call) async => {'textureId': 1},
      );
    for (final name in ['FlutterWebRTC/Texture1', 'FlutterWebRTC.Event']) {
      messenger.setMockStreamHandler(
        EventChannel(name),
        MockStreamHandler.inline(onListen: (_, _) {}),
      );
    }
    final server = FakeServer();
    final join = server.joinReply();
    (join['self'] as Map)['caps'] = ['subscribe', 'publish:video'];
    server.handler = (env) => switch (env['t']) {
      'room.join' => [Reply('ok', join)],
      'media.unpublish' => [Reply('ok', {})],
      _ => null,
    };
    final room = (await tester.runAsync(
      () => connectTo(server, capture: FakeCapture()),
    ))!;
    await tester.pumpWidget(
      MaterialApp(
        home: LiveParticipantTile(
          room: room,
          participantId: room.state.value.selfId!,
        ),
      ),
    );
    expect(find.byType(LiveVideoView), findsNothing);

    Future<bool> mirrored({required bool front}) async {
      await tester.runAsync(
        () => room.local.publishCamera(CameraOptions(frontFacing: front)),
      );
      await tester.pump();
      final view = tester.widget<LiveVideoView>(find.byType(LiveVideoView));
      await tester.runAsync(room.local.stopCamera);
      await tester.pump();
      return view.mirror;
    }

    expect(await mirrored(front: true), isTrue);
    expect(await mirrored(front: false), isFalse);
    expect(await mirrored(front: true), isTrue);

    await tester.pumpWidget(const SizedBox());
    await tester.runAsync(room.disconnect);
  });

  test('the type of ServerException.code is exported', () {
    const error = ServerException(ErrorCode.roomFull, 'full');
    expect(error.code, ErrorCode.roomFull);
  });
}
