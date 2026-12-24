import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_capture.dart';
import '../support/fake_server.dart';

Map<String, dynamic> camera(String id) => {
  'track': {
    'track_id': id,
    'owner': 'co',
    'kind': 'video',
    'source': 'camera',
    'paused': false,
    'layers': [
      {'id': 'r0'},
      {'id': 'r1'},
      {'id': 'r2'},
    ],
  },
  'rev': 5,
};

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late FakeServer server;

  setUp(() => server = FakeServer());

  void push(List<Out> frames) {
    final previous = server.handler;
    server.handler = (env) => switch (env['t']) {
      'test.push' => frames,
      'media.set_preference' || 'media.set_visibility' => [Reply('ok', {})],
      _ => previous?.call(env),
    };
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
  }

  List<Map<String, dynamic>> sent(String t) =>
      server.of(t).map(FakeServer.payload).toList();

  Future<LiveRoom> withRemoteCamera() async {
    final room = await connectTo(server);
    push([Push('track.published', camera('t1'))]);
    await until(() => room.subscriptions.value.containsKey('t1'));
    return room;
  }

  test('send_layers arriving before our publish returns is applied', () async {
    final join = server.joinReply();
    (join['self'] as Map)['caps'] = ['subscribe', 'publish:video'];
    server.handler = (env) =>
        env['t'] == 'room.join' ? [Reply('ok', join)] : null;
    final engines = <FakeMedia>[];
    final room = await connectTo(
      server,
      engines: engines,
      capture: FakeCapture(),
    );
    // FakeMedia.publish always returns 'track'.
    push([
      Push('media.send_layers', {'track_id': 'track', 'max_layer': 'r0'}),
    ]);
    await until(() => server.of('test.push').isNotEmpty);
    await Future<void>.delayed(const Duration(milliseconds: 50));
    await room.local.publishCamera();
    expect(engines.last.maxSendLayer['track'], 0, reason: 'held, then applied');

    push([
      Push('media.send_layers', {'track_id': 'track', 'max_layer': 'r2'}),
    ]);
    await until(() => engines.last.maxSendLayer['track'] == 2);
    await room.disconnect();
  });

  test('priority keeps the cap: one preference carries both', () async {
    final room = await withRemoteCamera();
    await room.layers.setMax('t1', LiveLayer.r0);
    await room.layers.setPriority('t1', LivePriority.high);
    expect(sent('media.set_preference').last, {
      'consumer_id': 'cons-t1',
      'max_layer': 'r0',
      'priority': 'high',
    });
    await room.disconnect();
  });

  test('visibility is reported, and the app background hides it', () async {
    final room = await withRemoteCamera();
    await room.layers.setVisibility(
      't1',
      visible: true,
      size: (width: 640, height: 360),
    );
    expect(sent('media.set_visibility').last, {
      'consumer_id': 'cons-t1',
      'visible': true,
      'size': {'w': 640, 'h': 360},
    });

    room.layers.setBackground(background: true);
    await until(() => sent('media.set_visibility').length == 2);
    expect(sent('media.set_visibility').last['visible'], false);
    room.layers.setBackground(background: false);
    await until(() => sent('media.set_visibility').length == 3);
    expect(sent('media.set_visibility').last, {
      'consumer_id': 'cons-t1',
      'visible': true,
      'size': {'w': 640, 'h': 360},
    });
    await room.disconnect();
  });

  test('views merge (any visible, largest size) and are debounced', () async {
    final room = await withRemoteCamera();
    final a = room.layers.attachView('t1')
      ..update(visible: true, width: 0, height: 0);
    await Future<void>.delayed(RoomLayers.viewDebounce * 2);
    expect(sent('media.set_visibility'), isEmpty, reason: 'no layout yet');

    final b = room.layers.attachView('t1');
    a.update(visible: true, width: 320, height: 180);
    b.update(visible: true, width: 640, height: 360);
    await until(() => sent('media.set_visibility').isNotEmpty);
    await Future<void>.delayed(RoomLayers.viewDebounce * 2);
    expect(
      sent('media.set_visibility'),
      [
        {
          'consumer_id': 'cons-t1',
          'visible': true,
          'size': {'w': 640, 'h': 360},
        },
      ],
      reason: 'one report for the burst, largest size',
    );

    b.dispose();
    await until(() => sent('media.set_visibility').length == 2);
    expect(sent('media.set_visibility').last['size'], {'w': 320, 'h': 180});
    a.update(visible: false, width: 320, height: 180);
    await until(() => sent('media.set_visibility').length == 3);
    expect(sent('media.set_visibility').last['visible'], false);
    await room.disconnect();
  });

  test('settings are reapplied after our reconnect', () async {
    final join = server.joinReply();
    (join['snapshot'] as Map)['tracks'] = [camera('t1')['track']];
    server.handler = (env) => switch (env['t']) {
      'room.join' => [Reply('ok', join)],
      'media.set_preference' || 'media.set_visibility' => [Reply('ok', {})],
      _ => null,
    };
    final room = await connectTo(server);
    await until(() => room.subscriptions.value.containsKey('t1'));
    await room.layers.setPriority('t1', LivePriority.low);
    await room.layers.setVisibility('t1', visible: false);

    server.conns.last.drop();
    await until(
      () =>
          sent('media.set_preference').length == 2 &&
          sent('media.set_visibility').length == 2,
    );
    expect(sent('media.set_preference').last['priority'], 'low');
    expect(sent('media.set_visibility').last['visible'], false);
    await room.disconnect();
  });

  test(
    'a republished track does not inherit "hidden" from its gone view',
    () async {
      final room = await withRemoteCamera();
      final view = room.layers.attachView('t1')
        ..update(visible: true, width: 640, height: 360);
      await until(() => sent('media.set_visibility').length == 1);

      // The publisher drops; the track and its view go away together.
      push([
        Push('track.unpublished', {
          'track_id': 't1',
          'reason': 'left',
          'rev': 6,
        }),
      ]);
      await until(() => !room.state.value.tracks.containsKey('t1'));
      view.dispose();
      await Future<void>.delayed(RoomLayers.viewDebounce * 2);

      push([Push('track.published', camera('t2')..['rev'] = 7)]);
      await until(() => room.subscriptions.value.containsKey('t2'));
      await Future<void>.delayed(const Duration(milliseconds: 100));
      expect(
        sent(
          'media.set_visibility',
        ).where((s) => s['consumer_id'] == 'cons-t2'),
        isEmpty,
        reason: 'nothing stale is reapplied',
      );
      await room.disconnect();
    },
  );

  test('a failing view report does not escape into the app', () async {
    final room = await withRemoteCamera();
    server.handler = (env) => env['t'] == 'media.set_visibility'
        ? [
            Reply('error', {'code': 'bad_request', 'message': 'nope'}),
          ]
        : null;
    room.layers.attachView('t1').update(visible: true, width: 10, height: 10);
    await until(() => server.of('media.set_visibility').isNotEmpty);
    await Future<void>.delayed(const Duration(milliseconds: 100));
    await room.disconnect(); // an uncaught error would have failed the test
  });
}
