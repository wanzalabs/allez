import 'package:allez/allez.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

Map<String, dynamic> person(String id, int idx, String role) => {
  'user_id': id,
  'idx': idx,
  'name': id,
  'role': role,
  'media': {'cam': true, 'mic': false},
  'tracks': <String>[],
  'joined_at': 1,
};

Map<String, dynamic> track(String id, String owner, String source) => {
  'track_id': id,
  'owner': owner,
  'kind': 'video',
  'source': source,
  'paused': false,
};

/// A host with a camera and a guest sharing a screen and a camera, in
/// Presentation; we are the audience.
Future<LiveRoom> presenting(FakeServer server) {
  final join = server.joinReply(role: 'audience');
  final snap = join['snapshot'] as Map<String, dynamic>;
  snap['participants'] = [
    ...(snap['participants'] as List),
    person('host', 1, 'host'),
    person('guest', 2, 'cohost'),
  ];
  // Out of order on purpose: the stage sorts by join order, camera first.
  snap['tracks'] = [
    track('scr-g', 'guest', 'screen'),
    track('cam-g', 'guest', 'camera'),
    track('cam-h', 'host', 'camera'),
  ];
  snap['state'] = {
    'scene': {
      'value': {'layout': 'screen'},
      'rev': 1,
      'by': 'host',
    },
  };
  server.handler = (env) => switch (env['t']) {
    'room.join' => [Reply('ok', join)],
    'test.push' => [
      Push('state.changed', {
        'key': 'scene',
        'value': {'layout': 'grid'},
        'rev': 2,
        'room_rev': 2,
        'by': 'host',
      }),
    ],
    _ => null,
  };
  return connectTo(server, options: const RoomOptions(autoSubscribe: false));
}

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  testWidgets('the stage follows the host scene, tile for tile', (
    tester,
  ) async {
    final room = await tester.runAsync(() => presenting(server));
    await tester.pumpWidget(
      MaterialApp(
        home: Center(
          child: SizedBox(
            width: 360,
            height: 640,
            child: LiveSceneStage(room: room!, landscape: false),
          ),
        ),
      ),
    );
    final stage = tester.getRect(find.byType(AspectRatio));
    // Where a tile should be: the compositor's pixels on 720×1280.
    Rect at(int x, int y, int w, int h) => Rect.fromLTWH(
      stage.left + x / 720 * stage.width,
      stage.top + y / 1280 * stage.height,
      w / 720 * stage.width,
      h / 1280 * stage.height,
    );
    void expectTile(String id, Rect want) {
      final got = tester.getRect(find.byKey(ValueKey(id)));
      for (final (a, b) in [
        (got.left, want.left),
        (got.top, want.top),
        (got.width, want.width),
        (got.height, want.height),
      ]) {
        expect(a, closeTo(b, 0.01), reason: id);
      }
    }

    // Presentation: the guest's screen large, then the presenter's camera
    // and the host's in the strip below (portrait).
    expectTile('scr-g', at(94, 20, 532, 948));
    expectTile('cam-g', at(198, 988, 152, 272));
    expectTile('cam-h', at(370, 988, 152, 272));
    expect(find.byType(RemoteVideoView), findsWidgets);

    // The host switches to Grid: join order, the guest's camera before
    // their screen.
    server.conns.single.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
    await tester.runAsync(
      () => until(() => room.state.value.shared['scene']!.revision == 2),
    );
    await tester.pump();
    final grid = arrangeScene(
      const Scene(SceneLayout.grid),
      const [
        StageVideo(id: 'cam-h', owner: 'host', screen: false, host: true),
        StageVideo(id: 'cam-g', owner: 'guest', screen: false, host: false),
        StageVideo(id: 'scr-g', owner: 'guest', screen: true, host: false),
      ],
      landscape: false,
    );
    for (final (id, r) in grid) {
      expectTile(
        id,
        Rect.fromLTWH(
          stage.left + r.left * stage.width,
          stage.top + r.top * stage.height,
          r.width * stage.width,
          r.height * stage.height,
        ),
      );
    }

    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
    await tester.runAsync(room.disconnect);
  });
}
