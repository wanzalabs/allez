import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:live_class/screens/member_parts.dart';
import 'package:live_class/screens/member_rail.dart';
import 'package:live_class/session/stage.dart';
import 'package:allez/allez.dart';

import 'fake_class.dart';

void main() {
  test('the large video follows the spotlight, and comes back', () async {
    final made = await FakeClass.open(
      coach: false,
      hosts: ['Darren'],
      others: ['Sarah'],
    );
    final session = made.session;
    made
      ..publish('Darren', source: 'camera')
      ..setScene(const Scene(SceneLayout.spotlight, focus: 'Sarah'));
    await until(() => session.room.shared[sceneKey] != null);
    expect(session.onStage?.id, 'Darren', reason: 'Sarah has no camera on');

    made.publish('Sarah', source: 'camera');
    await until(() => session.spotlit != null);
    expect(session.onStage?.id, 'Sarah');

    made.setScene(const Scene(SceneLayout.grid));
    await until(() => session.spotlit == null);
    expect(session.onStage?.id, 'Darren');
    session.dispose();
  });

  test('the coach stays the coach beside another host on air', () async {
    final made = await FakeClass.open(
      coach: false,
      hosts: ['Studio', 'Darren'],
    );
    final session = made.session;
    made.publish('Studio', source: 'camera');
    await until(() => session.hostsOnAir.isNotEmpty);
    expect(session.coach?.id, 'Studio', reason: 'the only one on air');
    made.publish('Darren', source: 'camera');
    await until(() => session.hostsOnAir.length == 2);
    expect(session.coach?.id, 'Darren');
    session.dispose();
  });

  test(
    'a shared screen is large, unless someone is in the spotlight',
    () async {
      final made = await FakeClass.open(
        coach: false,
        hosts: ['Darren'],
        others: ['Sarah'],
      );
      final session = made.session;
      made
        ..publish('Darren', source: 'camera')
        ..publish('Sarah', source: 'camera')
        ..publish('Darren', source: 'screen');
      await until(() => session.sharedScreen != null);
      expect(session.onStage, isNull);

      made.setScene(const Scene(SceneLayout.spotlight, focus: 'Sarah'));
      await until(() => session.sharedScreen == null);
      expect(session.onStage?.id, 'Sarah');

      made.setScene(const Scene(SceneLayout.screen));
      await until(() => session.sharedScreen != null);
      session.dispose();
    },
  );

  testWidgets('the coach moves to the side, and the large one has a name', (
    tester,
  ) async {
    final made = (await tester.runAsync(
      () => FakeClass.open(
        coach: false,
        hosts: ['Darren'],
        others: ['Sarah', 'Tom'],
      ),
    ))!;
    addTearDown(() => tester.runAsync(() async => made.session.dispose()));
    Widget screen() => MaterialApp(
      home: Scaffold(
        body: Row(
          children: [
            Expanded(child: StageName(made.session)),
            MemberRail(made.session),
          ],
        ),
      ),
    );
    Finder side(String id) => find.byKey(ValueKey(id));

    await tester.pumpWidget(screen());
    expect(side('Darren'), findsNothing);
    expect(side('Sarah'), findsOneWidget);
    expect(find.textContaining('Spotlight'), findsNothing);

    await tester.runAsync(() async {
      made
        ..publish('Sarah', source: 'camera')
        ..setScene(const Scene(SceneLayout.spotlight, focus: 'Sarah'));
      await until(() => made.session.spotlit != null);
    });
    await tester.pumpWidget(Container());
    await tester.pumpWidget(screen());
    expect(side('Darren'), findsOneWidget);
    expect(side('Sarah'), findsNothing);
    expect(find.text('Spotlight · Sarah'), findsOneWidget);
  });
}
