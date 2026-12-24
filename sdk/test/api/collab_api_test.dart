import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

Map<String, dynamic> _chat(String id, String text, int rev) => {
  'message_id': id,
  'from': 'me',
  'text': text,
  'ts': 1,
  'rev': rev,
};

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  test(
    'chat in flight when the connection drops is retried once, same id',
    () async {
      final seen = <String>{};
      server.handler = (env) {
        if (env['t'] == 'room.join' && seen.isNotEmpty) {
          // Like a real server, later snapshots include the posted message.
          final reply = server.joinReply();
          (reply['snapshot'] as Map)['chat_tail'] = [_chat('m1', 'hello', 5)];
          return [Reply('ok', reply)];
        }
        if (env['t'] != 'chat.send') return null;
        final clientId = FakeServer.payload(env)['client_msg_id'] as String;
        if (seen.add(clientId)) {
          // Accepted and broadcast, but the reply is lost.
          return [Push('chat.message', _chat('m1', 'hello', 5)), Drop()];
        }
        return [
          Reply('ok', {'message_id': 'm1', 'ts': 1}),
        ]; // dedup: original id, no new broadcast
      };
      final room = await connectTo(server);

      final id = await room.chat.send('hello');

      expect(id, 'm1');
      final sends = server.of('chat.send');
      expect(sends.length, 2);
      expect(
        FakeServer.payload(sends[0])['client_msg_id'],
        FakeServer.payload(sends[1])['client_msg_id'],
        reason: 'same idempotency key on retry',
      );
      expect(
        room.chat.messages.value.map((m) => m.id),
        ['m1'],
        reason: 'exactly one message',
      );
      await room.disconnect();
    },
  );

  test('send while reconnecting fails fast', () async {
    final room = await connectTo(server);
    server.handler = (env) => env['t'] == 'room.join' ? [Drop()] : null;
    server.conns.single.drop();
    await until(
      () => room.state.value.connection == LiveConnectionState.reconnecting,
    );
    await expectLater(
      room.chat.send('nope'),
      throwsA(isA<NotConnectedException>()),
    );
    await room.disconnect();
  });

  test(
    'shared.update retries a conflict after the newer value arrives',
    () async {
      var calls = 0;
      server.handler = (env) {
        if (env['t'] != 'state.set') return null;
        calls++;
        if (calls == 1) {
          // Someone else wrote first: conflict, then their change arrives.
          return [
            Reply('error', {'code': 'conflict', 'message': 'stale'}),
            Push('state.changed', {
              'key': 'votes',
              'value': 10,
              'rev': 6,
              'room_rev': 6,
              'by': 'other',
            }),
          ];
        }
        return [
          Reply('ok', {'rev': 7}),
        ];
      };
      final room = await connectTo(server);

      final rev = await room.shared.update(
        'votes',
        (old) => ((old as int?) ?? 0) + 1,
      );

      expect(rev, 7);
      final sets = server.of('state.set').map(FakeServer.payload).toList();
      expect(sets.map((d) => d['if_rev']), [0, 6]);
      expect(sets.map((d) => d['value']), [
        1,
        11,
      ], reason: 'recomputed from the newer value');
      await room.disconnect();
    },
  );

  test(
    'shared values and chat follow server events; history prepends',
    () async {
      final room = await connectTo(server);
      final keys = <String>[];
      room.shared.values.addListener(
        () => keys.add(room.shared.values.value.keys.join(',')),
      );
      server.handler = (env) => switch (env['t']) {
        'test.push' => [
          Push('state.changed', {
            'key': 'agenda',
            'value': {'step': 1},
            'rev': 5,
            'room_rev': 5,
            'by': 'host',
          }),
          Push('chat.message', _chat('m1', 'hi', 6)),
          Push('chat.message', _chat('m1', 'hi', 6)), // duplicate delivery
        ],
        'chat.history' => [
          Reply('ok', {
            'messages': [_chat('m0', 'older', 2)],
            'has_more': false,
          }),
        ],
        _ => null,
      };
      // Server-side trigger: makes the fake server push the events above.
      server.conns.single.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
      await until(() => room.chat.messages.value.isNotEmpty);

      expect(room.shared['agenda']!.value, {'step': 1});
      expect(room.shared['agenda']!.revision, 5);
      expect(keys, ['agenda']);
      expect(room.state.value.revision, 6);
      expect(room.chat.messages.value.length, 1, reason: 'deduplicated');

      expect(await room.chat.loadOlder(), isFalse);
      expect(room.chat.messages.value.map((m) => m.id), ['m0', 'm1']);
      await room.disconnect();
    },
  );
}
