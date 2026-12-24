import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_capture.dart';
import '../support/fake_server.dart';

Map<String, dynamic> camera(String id, {String owner = 'co'}) => {
  'track': {
    'track_id': id,
    'owner': owner,
    'kind': 'video',
    'source': 'camera',
    'paused': false,
    'layers': [
      {'id': 'r0', 'max_bitrate_bps': 150000},
      {'id': 'r1', 'max_bitrate_bps': 500000},
      {'id': 'r2', 'max_bitrate_bps': 2000000},
    ],
  },
  'rev': 5,
};

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  void push(List<Out> frames) {
    server.handler = (env) => switch (env['t']) {
      'test.push' => frames,
      'media.set_preference' => [Reply('ok', {})],
      _ => null,
    };
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
  }

  List<Map<String, dynamic>> preferences() =>
      server.of('media.set_preference').map(FakeServer.payload).toList();

  test('tracks carry their layers; caps follow the publisher', () async {
    final room = await connectTo(server);
    push([Push('track.published', camera('t1'))]);
    await until(() => room.subscriptions.value.containsKey('t1'));
    expect(room.state.value.tracks['t1']!.layers, LiveLayer.values);

    await room.layers.setMax('t1', LiveLayer.r0);
    expect(preferences().last, {
      'consumer_id': 'cons-t1',
      'max_layer': 'r0',
      'priority': 'normal',
    });
    expect(room.layers.maxOf('t1'), LiveLayer.r0);

    // The publisher reconnects and republishes under a new id: the cap
    // follows (keyed by publisher and source) and is applied on subscribe.
    push([
      Push('track.unpublished', {'track_id': 't1', 'reason': 'left', 'rev': 6}),
      Push('track.published', camera('t2')..['rev'] = 7),
    ]);
    await until(() => preferences().length == 2);
    expect(preferences().last, {
      'consumer_id': 'cons-t2',
      'max_layer': 'r0',
      'priority': 'normal',
    });

    await room.layers.setMax('t2', null);
    expect(preferences().last, {
      'consumer_id': 'cons-t2',
      'priority': 'normal',
    }, reason: 'uncap');
    await room.disconnect();
  });

  test('a cap set before subscribing is applied on subscribe', () async {
    final room = await connectTo(
      server,
      options: const RoomOptions(autoSubscribe: false),
    );
    push([Push('track.published', camera('t1'))]);
    await until(() => room.state.value.tracks.containsKey('t1'));
    await room.layers.setMax('t1', LiveLayer.r1);
    expect(preferences(), isEmpty, reason: 'nothing to cap yet');

    await room.subscribe('t1');
    await until(() => preferences().isNotEmpty);
    expect(preferences().single, {
      'consumer_id': 'cons-t1',
      'max_layer': 'r1',
      'priority': 'normal',
    });
    await room.disconnect();
  });

  test('subscription.layer becomes SubscriptionLayerChanged', () async {
    final room = await connectTo(server);
    final events = <RoomEvent>[];
    room.events.listen(events.add);
    push([Push('track.published', camera('t1'))]);
    await until(() => room.subscriptions.value.containsKey('t1'));
    push([
      Push('subscription.layer', {
        'consumer_id': 'cons-t1',
        'layer': 'r0',
        'reason': 'preference',
      }),
      Push('subscription.layer', {
        'consumer_id': 'cons-t1',
        'layer': null,
        'reason': 'publisher',
      }),
    ]);
    await until(() => events.whereType<SubscriptionLayerChanged>().length == 2);
    final changes = events.whereType<SubscriptionLayerChanged>().toList();
    expect(
      changes.map((e) => (e.trackId, e.layer, e.reason)),
      [('t1', LiveLayer.r0, 'preference'), ('t1', null, 'publisher')],
    );
    await room.disconnect();
  });

  test('cameras are published with simulcast unless turned off', () async {
    for (final simulcast in [true, false]) {
      final join = server.joinReply();
      (join['self'] as Map)['caps'] = ['subscribe', 'publish:video'];
      server.handler = (env) =>
          env['t'] == 'room.join' ? [Reply('ok', join)] : null;
      final engines = <FakeMedia>[];
      final room = await connectTo(
        server,
        engines: engines,
        capture: FakeCapture(),
        options: RoomOptions(simulcast: simulcast),
      );
      await room.local.publishCamera();
      expect(engines.last.published.single.simulcast, simulcast);
      await room.disconnect();
    }
  });

  test('our own reconnect re-subscribes and reapplies the cap', () async {
    final join = server.joinReply();
    (join['snapshot'] as Map)['tracks'] = [camera('t1')['track']];
    server.handler = (env) => switch (env['t']) {
      'room.join' => [Reply('ok', join)],
      'media.set_preference' => [Reply('ok', {})],
      _ => null,
    };
    final room = await connectTo(server);
    await until(() => room.subscriptions.value.containsKey('t1'));
    await room.layers.setMax('t1', LiveLayer.r0);
    expect(preferences(), hasLength(1));

    server.conns.last.drop(); // network loss: new connection, new consumer
    await until(() => server.conns.length == 2 && preferences().length == 2);
    expect(preferences().last, {
      'consumer_id': 'cons-t1',
      'max_layer': 'r0',
      'priority': 'normal',
    });
    await room.disconnect();
  });
}
