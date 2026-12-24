import 'package:allez/allez.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

Map<String, dynamic> person(String id, int idx, String role) => {
  'user_id': id,
  'idx': idx,
  'name': id == 'host' ? 'Abebe Host' : 'Ruth Guest',
  'role': role,
  'media': {'cam': false, 'mic': false},
  'tracks': <String>[],
  'joined_at': 1,
};

/// A room with a host (camera, no mic) and a co-host (no tracks); we are
/// the audience.
Future<LiveRoom> roomWithGuests(FakeServer server) {
  final join = server.joinReply(role: 'audience');
  final snap = join['snapshot'] as Map<String, dynamic>;
  snap['participants'] = [
    ...(snap['participants'] as List),
    person('host', 1, 'host'),
    person('guest', 2, 'cohost'),
  ];
  snap['tracks'] = [
    {
      'track_id': 'cam-h',
      'owner': 'host',
      'kind': 'video',
      'source': 'camera',
      'paused': false,
    },
  ];
  server.handler = (env) =>
      env['t'] == 'room.join' ? [Reply('ok', join)] : null;
  return connectTo(server, options: const RoomOptions(autoSubscribe: false));
}

Widget app(Widget child) => MaterialApp(
  home: Center(child: SizedBox(width: 360, height: 640, child: child)),
);

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  testWidgets('the grid shows everyone on camera, with placeholders', (
    tester,
  ) async {
    final room = await tester.runAsync(() => roomWithGuests(server));
    await tester.pumpWidget(app(LiveGrid(room: room!)));
    expect(
      find.byType(LiveParticipantTile),
      findsNWidgets(2),
      reason: 'not us',
    );
    expect(find.text('Abebe Host'), findsOneWidget);
    expect(find.text('RG'), findsOneWidget, reason: "the guest's initials");
    expect(
      find.byIcon(Icons.mic_off),
      findsNWidgets(2),
      reason: 'neither publishes a microphone',
    );
    // Unmount first: tiles report their views going away after a debounce.
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
    await tester.runAsync(room.disconnect);
  });

  testWidgets('the stage: host on the main tile at high priority, the '
      'guest in the strip; pinning swaps them', (tester) async {
    final room = await tester.runAsync(() => roomWithGuests(server));
    final tapped = <String>[];
    Widget stage(String? main) => app(
      LiveStage(room: room!, main: main, onTap: (p) => tapped.add(p.id)),
    );
    await tester.pumpWidget(stage(null));
    await tester.pump();
    final squares = find.descendant(
      of: find.byType(GestureDetector),
      matching: find.byType(LiveParticipantTile),
    );
    expect(squares, findsOneWidget);
    expect(
      tester.widget<LiveParticipantTile>(squares).participantId,
      'guest',
    );
    expect(room!.layers.priorityOf('cam-h'), LivePriority.high);

    await tester.tap(squares);
    await tester.pump(const Duration(milliseconds: 500));
    expect(tapped, ['guest']);
    await tester.pumpWidget(stage('guest'));
    await tester.pump();
    expect(
      tester.widget<LiveParticipantTile>(squares).participantId,
      'host',
    );
    expect(
      room.layers.priorityOf('cam-h'),
      LivePriority.normal,
      reason: 'back to normal once off the main tile',
    );
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
    await tester.runAsync(room.disconnect);
  });
}
