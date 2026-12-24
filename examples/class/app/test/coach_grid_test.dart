import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:live_class/screens/coach_grid.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/person_video.dart';
import 'package:allez/allez.dart';

import 'fake_class.dart';

void main() {
  /// The grid with [people] in it, on 400 × 520.
  Future<void> show(
    WidgetTester tester,
    int people, {
    String? spotlight,
  }) async {
    final made = await tester.runAsync(
      () => FakeClass.open(others: [for (var i = 1; i <= people; i++) 'P$i']),
    );
    addTearDown(() => tester.runAsync(() async => made!.session.dispose()));
    if (spotlight != null) {
      await tester.runAsync(() async {
        made!
          ..publish(spotlight, source: 'camera', paused: true)
          ..setScene(Scene(SceneLayout.spotlight, focus: spotlight));
        await until(() => made.session.spotlit != null);
      });
    }
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 400,
              height: 520,
              child: CoachGrid(
                session: made!.session,
                columns: 2,
                onTap: () {},
              ),
            ),
          ),
        ),
      ),
    );
  }

  Size tile(WidgetTester tester, String id) =>
      tester.getSize(find.byKey(ValueKey(id)));

  testWidgets('one person fills the screen', (tester) async {
    await show(tester, 1);
    expect(tile(tester, 'P1'), const Size(400, 520));
  });

  testWidgets('two people get tiles, not two long strips', (tester) async {
    await show(tester, 2);
    expect(tile(tester, 'P1').width, 196);
    expect(tile(tester, 'P1').height, closeTo(274, 1));
  });

  testWidgets('who is in the spotlight is large, above the others', (
    tester,
  ) async {
    await show(tester, 4, spotlight: 'P2');
    expect(tile(tester, 'P2'), const Size(400, 372));
    expect(tile(tester, 'P1'), const Size(112, 140));
    expect(find.text('Spotlight'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('before anybody joins, the coach is there', (tester) async {
    await show(tester, 0);
    expect(find.text("You're live"), findsOneWidget);
    expect(find.byType(PersonVideo), findsOneWidget);
  });

  testWidgets('three people share it in two rows', (tester) async {
    await show(tester, 3);
    expect(tile(tester, 'P1').width, lessThan(200));
    expect(tile(tester, 'P1').height, greaterThan(250));
    expect(find.textContaining('Scroll'), findsNothing);
  });

  testWidgets('many people scroll, and the count goes down', (tester) async {
    await show(tester, 9);
    expect(tile(tester, 'P1').height, 140);
    expect(find.text('Scroll for 3 more attendees'), findsOneWidget);

    await tester.drag(find.byType(GridView), const Offset(0, -600));
    await tester.pump();
    expect(find.textContaining('Scroll'), findsNothing);
    expect(find.byKey(const ValueKey('P9')), findsOneWidget);
  });
}
