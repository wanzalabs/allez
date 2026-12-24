import 'dart:convert';

import 'package:allez/allez.dart';
import 'package:allez/src/data/cbor.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

String batch(List<List<Object?>> rows) =>
    base64.encode(Cbor.encode([0, 'batch', 0, 1, rows]));

void main() {
  late FakeServer server;

  setUp(() {
    server = FakeServer();
    server.handler = (env) {
      switch (env['t']) {
        case 'room.join':
          final reply = server.joinReply();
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
          snap['data'] = {
            'hr': batch([
              [
                1,
                3,
                1000,
                {'bpm': 120},
              ],
            ]),
          };
          return [Reply('ok', reply)];
        case 'data.open':
          return [
            Reply('ok', {'track_id': 'd_1', 'topic_id': 0}),
          ];
        case 'data.subscribe':
          return [
            Reply('ok', {'topic_id': 0}),
          ];
        case 'data.send' || 'data.close' || 'data.unsubscribe':
          return [Reply('ok', {})];
        case 'test.server':
          return [
            Push('data.batch', {
              'topic': 'hr',
              'frame': batch([
                [
                  serverIndex,
                  1,
                  3000,
                  {'bpm': 0},
                ],
              ]),
            }),
          ];
        case 'test.push':
          return [
            Push('data.batch', {
              'topic': 'hr',
              'frame': batch([
                [
                  1,
                  4,
                  2000,
                  {'bpm': 121},
                ],
              ]),
            }),
          ];
      }
      return null;
    };
  });

  List<Map<String, dynamic>> sent(String type) =>
      server.of(type).map(FakeServer.payload).toList();

  test('latest is seeded from the join snapshot', () async {
    final room = await connectTo(server);
    final hr = room.data.latest('hr');
    expect(hr.value.keys, ['a']);
    expect(hr.value['a']!.payload, {'bpm': 120});
    expect(hr.value['a']!.seq, 3);
    await room.disconnect();
  });

  test('publish sends numbered CBOR samples; close stops', () async {
    final room = await connectTo(server);
    final pub = await room.data.publish('hr');
    await pub.send({'bpm': 99});
    await pub.send({'bpm': 100});
    final frames = [
      for (final d in sent('data.send'))
        Cbor.decode(base64.decode((d['samples'] as List).single as String)),
    ];
    expect(frames, [
      [
        0,
        0,
        1,
        isA<int>(),
        {'bpm': 99},
      ],
      [
        0,
        0,
        2,
        isA<int>(),
        {'bpm': 100},
      ],
    ]);
    await pub.close();
    expect(sent('data.close').single, {'topic': 'hr'});
    expect(() => pub.send({'bpm': 1}), throwsStateError);
    await room.disconnect();
  });

  test('samples subscribe while listened to and update latest', () async {
    final room = await connectTo(server);
    final got = <DataSample>[];
    final sub = room.data.samples('hr').listen(got.add);
    await until(() => sent('data.subscribe').isNotEmpty);
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
    await until(() => got.isNotEmpty);
    expect(got.single.from, 'a');
    expect(got.single.payload, {'bpm': 121});
    expect(room.data.latest('hr').value['a']!.seq, 4);
    await sub.cancel();
    expect(sent('data.unsubscribe').single, {'topic': 'hr'});
    await room.disconnect();
  });

  test('samples from the server come from "server"', () async {
    final room = await connectTo(server);
    final got = <DataSample>[];
    final sub = room.data.samples('hr').listen(got.add);
    await until(() => sent('data.subscribe').isNotEmpty);
    server.conns.last.send('{"v":0,"t":"test.server","ts":1,"d":{}}');
    await until(() => got.isNotEmpty);
    expect(got.single.from, serverSender);
    expect(room.data.latest('hr').value[serverSender]!.payload, {'bpm': 0});
    await sub.cancel();
    await room.disconnect();
  });

  test('aggregate frames update aggregates, ranked by user', () async {
    server.handler = (env) => switch (env['t']) {
      'room.join' => [Reply('ok', _joinWithA(server))],
      'data.subscribe' => [
        Reply('ok', {'topic_id': 0}),
      ],
      'test.push' => [
        Push('data.batch', {
          'topic': 'hr',
          'frame': base64.encode(
            Cbor.encode([
              0,
              'agg',
              0,
              5,
              {
                'max:bpm': 150,
                'topN:bpm:2': [
                  [1, 150],
                  [0, 120],
                ],
              },
            ]),
          ),
        }),
      ],
      _ => null,
    };
    final room = await connectTo(server);
    final sub = room.data.samples('hr').listen((_) {});
    await until(() => sent('data.subscribe').isNotEmpty);
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
    final agg = room.data.aggregates('hr');
    await until(() => agg.value.isNotEmpty);
    expect(agg.value['max:bpm'], 150);
    expect(agg.value['topN:bpm:2'], [
      (user: 'a', value: 150),
      (user: 'me', value: 120),
    ]);
    await sub.cancel();
    await room.disconnect();
  });

  test('a reconnect restores publishers and subscriptions', () async {
    final room = await connectTo(server);
    await room.data.publish('hr');
    final sub = room.data.samples('hr').listen((_) {});
    await until(() => sent('data.subscribe').length == 1);
    server.conns.last.drop();
    await until(
      () =>
          server.conns.length == 2 &&
          sent('data.open').length == 2 &&
          sent('data.subscribe').length == 2,
    );
    await sub.cancel();
    await room.disconnect();
  });
}

Map<String, dynamic> _joinWithA(FakeServer server) {
  final reply = server.joinReply();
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
  return reply;
}
