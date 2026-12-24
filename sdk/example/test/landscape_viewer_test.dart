import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:allez_example/widgets/landscape_viewer.dart';

void main() {
  testWidgets(
    'full screen sideways: bars hidden, tap shows controls, they fade',
    (tester) async {
      final modes = <Object?>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'SystemChrome.setEnabledSystemUIMode') {
            modes.add(call.arguments);
          }
          return null;
        },
      );
      await tester.pumpWidget(
        const MaterialApp(
          home: LandscapeViewer(
            video: SizedBox.expand(child: Text('video')),
            controls: Align(
              alignment: Alignment.topRight,
              child: Text('controls'),
            ),
            hideAfter: Duration(seconds: 4),
          ),
        ),
      );
      double opacity() => tester
          .widget<AnimatedOpacity>(find.byKey(const Key('landscape-controls')))
          .opacity;
      expect(modes, [
        'SystemUiMode.immersiveSticky',
      ], reason: 'system bars hidden');
      expect(opacity(), 0, reason: 'controls hidden at first');

      await tester.tap(find.byKey(const Key('landscape-video')));
      await tester.pump();
      expect(opacity(), 1, reason: 'a tap shows the controls');

      await tester.pump(const Duration(seconds: 3));
      expect(opacity(), 1);
      await tester.pump(const Duration(seconds: 2));
      expect(opacity(), 0, reason: 'they fade after hideAfter');

      await tester.tap(find.byKey(const Key('landscape-video')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('landscape-video')));
      await tester.pump();
      expect(opacity(), 0, reason: 'a second tap hides them at once');

      await tester.pumpWidget(const SizedBox());
      expect(
        modes.last,
        'SystemUiMode.edgeToEdge',
        reason: 'upright again: bars restored',
      );
    },
  );
}
