import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:live_class/screens/member_parts.dart';
import 'package:live_class/screens/member_rail.dart';
import 'package:live_class/screens/member_screen.dart';
import 'package:live_class/session/devices.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/chat.dart';
import 'package:live_class/ui/person_video.dart';
import 'package:live_class/ui/reps.dart';

import 'fake_class.dart';

void main() {
  setUpAll(() async {
    // The test font is wider than the app's.
    final inter = FontLoader('Inter');
    inter.addFont(rootBundle.load('assets/fonts/Inter.ttf'));
    await inter.load();
  });

  setUp(() {
    // No plugin in a test: views get a texture, and stay empty.
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(
      const MethodChannel('FlutterWebRTC.Method'),
      (call) async => switch (call.method) {
        'createVideoRenderer' => {'textureId': 1},
        'getSources' => {'sources': <Object>[]},
        _ => null,
      },
    );
    for (final name in ['FlutterWebRTC/Texture1', 'FlutterWebRTC.Event']) {
      messenger.setMockMethodCallHandler(
        MethodChannel(name),
        (_) async => null,
      );
    }
  });

  for (final (name, size) in const [
    ('upright', Size(411, 923)),
    ('lying', Size(923, 411)),
  ]) {
    testWidgets('nothing covers a shared screen, $name', (tester) async {
      tester.view
        ..devicePixelRatio = 1
        ..physicalSize = size;
      addTearDown(tester.view.reset);
      final made = (await tester.runAsync(
        () => FakeClass.open(
          coach: false,
          hosts: ['Darren'],
          others: ['Sarah', 'Tom', 'Aoife', 'Eoin'],
        ),
      ))!;
      final session = made.session;
      await tester.runAsync(() async {
        made.publish('Darren', source: 'screen');
        await until(() => session.sharedScreen != null);
      });
      final devices = Devices();
      final chat = ChatView(session);
      addTearDown(() async {
        chat.dispose();
        devices.dispose();
        await tester.runAsync(() async => session.dispose());
      });

      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: MemberScreen(
              session: session,
              devices: devices,
              chat: chat,
              joining: false,
              onJoin: () {},
              onLeave: () {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(seconds: 1));
      final screen = tester.getRect(find.byType(SharedScreen));
      expect(screen.width, greaterThan(400));
      expect(screen.height, greaterThan(230));
      for (final over in [MyReps, CoachCount, MemberRail, StageName, Close]) {
        expect(
          tester.getRect(find.byType(over)).overlaps(screen),
          isFalse,
          reason: '$over',
        );
      }
      expect(tester.takeException(), isNull);
      // What the views told the server, until it is given up on.
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 11));
    });
  }
}
