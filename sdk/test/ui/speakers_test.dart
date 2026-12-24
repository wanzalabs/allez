import 'package:allez/allez.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';
import 'layouts_test.dart' show app, person;

/// A host and a co-host, both on camera; we are the audience. Each
/// `test.push` makes the server send the next of [pushes].
Future<LiveRoom> room(FakeServer server, List<Push> pushes) {
  final join = server.joinReply(role: 'audience');
  final snap = join['snapshot'] as Map<String, dynamic>;
  snap['participants'] = [
    ...(snap['participants'] as List),
    person('host', 1, 'host'),
    person('guest', 2, 'cohost'),
  ];
  snap['tracks'] = [
    for (final (id, owner) in [('cam-h', 'host'), ('cam-g', 'guest')])
      {
        'track_id': id,
        'owner': owner,
        'kind': 'video',
        'source': 'camera',
        'paused': false,
      },
  ];
  server.handler = (env) => switch (env['t']) {
    'room.join' => [Reply('ok', join)],
    'test.push' => [pushes.removeAt(0)],
    _ => null,
  };
  return connectTo(server, options: const RoomOptions(autoSubscribe: false));
}

Push speakers(String? dominant, List<String> speaking) =>
    Push('room.speakers', {'dominant': ?dominant, 'speaking': speaking});

void next(FakeServer server) =>
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  testWidgets('room.speakers drives the rings and a following stage', (
    tester,
  ) async {
    final r = await tester.runAsync(
      () => room(server, [
        speakers(null, ['guest']),
        speakers('guest', ['guest', 'host']),
        speakers('guest', []),
      ]),
    );
    final room_ = r!;
    expect(room_.speakers.value, LiveSpeakers.none);
    await tester.pumpWidget(app(LiveStage(room: room_, followSpeaker: true)));
    await tester.pump();
    LiveParticipantTile mainTile() => tester.widget<LiveParticipantTile>(
      find
          .byType(LiveParticipantTile)
          .evaluate()
          .map((e) => find.byWidget(e.widget))
          .firstWhere(
            (f) => find
                .ancestor(of: f, matching: find.byType(GestureDetector))
                .evaluate()
                .isEmpty,
          ),
    );
    expect(mainTile().participantId, 'host', reason: 'nobody has the floor');
    expect(find.byKey(LiveParticipantTile.speakingKey), findsNothing);

    await tester.runAsync(() async {
      next(server);
      await Future<void>.delayed(const Duration(milliseconds: 20));
    });
    await tester.pump();
    expect(room_.speakers.value.isSpeaking('guest'), isTrue);
    expect(find.byKey(LiveParticipantTile.speakingKey), findsOneWidget);
    expect(
      mainTile().participantId,
      'host',
      reason: 'speaking is not the floor',
    );

    await tester.runAsync(() async {
      next(server);
      await Future<void>.delayed(const Duration(milliseconds: 20));
    });
    await tester.pump();
    expect(find.byKey(LiveParticipantTile.speakingKey), findsNWidgets(2));
    expect(mainTile().participantId, 'guest', reason: 'the stage follows');
    expect(room_.layers.priorityOf('cam-g'), LivePriority.high);
    expect(room_.layers.priorityOf('cam-h'), LivePriority.normal);

    await tester.runAsync(() async {
      next(server);
      await Future<void>.delayed(const Duration(milliseconds: 20));
    });
    await tester.pump();
    expect(find.byKey(LiveParticipantTile.speakingKey), findsNothing);
    expect(
      mainTile().participantId,
      'guest',
      reason: 'silence keeps the floor',
    );

    await tester.pumpWidget(app(LiveStage(room: room_)));
    await tester.pump();
    expect(mainTile().participantId, 'host', reason: 'not following: the host');

    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
    await tester.runAsync(room_.disconnect);
  });
}
