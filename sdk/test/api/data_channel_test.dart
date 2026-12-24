import 'dart:convert';

import 'package:allez/allez.dart';
import 'package:allez/src/data/cbor.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

Map<String, dynamic> decl(String delivery) => {
  'schema': <String, dynamic>{},
  'delivery': delivery,
  'rate_in_hz': 4,
  'rate_out_hz': 1,
  'fanout': 'all',
};

void main() {
  late FakeServer server;

  setUp(() {
    server = FakeServer();
    server.handler = (env) {
      switch (env['t']) {
        case 'room.join':
          final reply = server.joinReply();
          (reply['room'] as Map<String, dynamic>)['policy'] = {
            'data_tracks': {'hr': decl('latest'), 'score': decl('every')},
          };
          final snap = reply['snapshot'] as Map<String, dynamic>;
          (snap['participants'] as List).add({
            'user_id': 'a',
            'idx': 1,
            'name': 'a',
            'role': 'audience',
            'media': {'cam': false, 'mic': false},
            'tracks': <String>[],
            'joined_at': 1,
          });
          return [Reply('ok', reply)];
        case 'media.capabilities':
          return [
            Reply('ok', {'router_rtp_capabilities': <String, dynamic>{}}),
          ];
        case 'data.open':
          return [
            Reply('ok', {'track_id': 'd_1', 'topic_id': 1}),
          ];
        case 'data.subscribe':
          return [
            Reply('ok', {'topic_id': 0}),
          ];
        case 'data.send' || 'data.close' || 'data.unsubscribe':
          return [Reply('ok', {})];
      }
      return null;
    };
  });

  List<Map<String, dynamic>> sent(String type) =>
      server.of(type).map(FakeServer.payload).toList();

  test('latest topics publish over a DataChannel', () async {
    final engines = <FakeMedia>[];
    final room = await connectTo(
      server,
      engines: engines,
      dataChannels: true,
    );
    final pub = await room.data.publish('hr');
    expect(pub.overChannel, isTrue);
    await pub.send({'bpm': 90});
    expect(sent('data.open'), isEmpty, reason: 'the engine opens it');
    expect(sent('data.send'), isEmpty);
    final frame = Cbor.decode(engines.last.dataSent['hr']!.single);
    expect(frame, [
      0,
      0,
      1,
      isA<int>(),
      {'bpm': 90},
    ], reason: 'topic id from the declared topics, by name');
    await room.disconnect();
  });

  test(
    'every topics publish over the WebSocket (client library limit)',
    () async {
      final room = await connectTo(server, dataChannels: true);
      final pub = await room.data.publish('score');
      expect(pub.overChannel, isFalse);
      await pub.send({'s': 1});
      expect(sent('data.open').single, {'topic': 'score'});
      expect(sent('data.send'), hasLength(1));
      await room.disconnect();
    },
  );

  test('subscriptions receive over a DataChannel', () async {
    final engines = <FakeMedia>[];
    final room = await connectTo(
      server,
      engines: engines,
      dataChannels: true,
    );
    final got = <DataSample>[];
    final sub = room.data.samples('hr').listen(got.add);
    await until(() => engines.last.dataIn.containsKey('hr'));
    expect(sent('data.subscribe'), isEmpty);
    engines.last.dataIn['hr']!(
      Cbor.encode([
        0,
        'batch',
        0,
        1,
        [
          [
            1,
            5,
            1000,
            {'bpm': 77},
          ],
        ],
      ]),
    );
    await until(() => got.isNotEmpty);
    expect(got.single.from, 'a');
    expect(got.single.payload, {'bpm': 77});
    await sub.cancel();
    expect(engines.last.dataIn, isEmpty, reason: 'channel closed');
    expect(sent('data.unsubscribe').single, {'topic': 'hr'});
    await room.disconnect();
  });

  test('without channels everything uses the WebSocket', () async {
    final room = await connectTo(server);
    final pub = await room.data.publish('hr');
    expect(pub.overChannel, isFalse);
    await pub.send({'bpm': 1});
    expect(sent('data.send'), hasLength(1));
    final frame =
        Cbor.decode(
              base64.decode(
                (sent('data.send').single['samples'] as List).single as String,
              ),
            )!
            as List;
    expect(frame[1], 1, reason: 'topic id from data.open');
    final sub = room.data.samples('hr').listen((_) {});
    await until(() => sent('data.subscribe').isNotEmpty);
    await sub.cancel();
    await room.disconnect();
  });
}
