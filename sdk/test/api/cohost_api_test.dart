import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  test(
    'media.stop is handled and answered; capabilities follow role',
    () async {
      final room = await connectTo(server);
      server.handler = (env) => env['t'] == 'test.demote'
          ? [
              Push('role.changed', {
                'user_id': 'me',
                'role': 'audience',
                'caps': ['subscribe'],
                'by': 'host',
                'rev': 9,
              }),
            ]
          : null;
      server.conns.single.send('{"v":0,"t":"test.demote","ts":1,"d":{}}');
      await until(() => !room.state.value.capabilities.contains('chat:send'));
      expect(room.state.value.capabilities, {'subscribe'});

      // A server command: the client must answer with ok + re.
      server.handler = (env) => env['t'] == 'test.stop'
          ? [
              Command('s-1', 'media.stop', {
                'track_ids': ['t1'],
                'reason': 'demoted',
              }),
            ]
          : null;
      server.conns.single.send('{"v":0,"t":"test.stop","ts":1,"d":{}}');
      await until(() => server.requests.any((r) => r['re'] == 's-1'));
      final answer = server.requests.firstWhere((r) => r['re'] == 's-1');
      expect(answer['t'], 'ok');
      await room.disconnect();
    },
  );

  test('stepDown asks to be audience', () async {
    final room = await connectTo(server);
    server.handler = (env) =>
        env['t'] == 'role.set' ? [Reply('ok', <String, dynamic>{})] : null;
    await room.cohost.stepDown();
    final sent = server.requests.firstWhere((r) => r['t'] == 'role.set');
    expect(sent['d'], {'user_id': 'me', 'role': 'audience'});
    await room.disconnect();
  });

  test('says when the room started', () async {
    final room = await connectTo(server);
    expect(room.state.value.startedAt?.millisecondsSinceEpoch, 1700000000000);
    await room.disconnect();
  });

  test('request sends cohost_request; invites follow server events', () async {
    server.handler = (env) => switch (env['t']) {
      'invite.create' => [
        Push('invite.created', {
          'invite': {
            'invite_id': 'i1',
            'kind': 'cohost_request',
            'from': 'me',
            'status': 'pending',
            'created_at': 1,
            'expires_at': 61000,
          },
          'rev': 5,
        }),
        Reply('ok', {
          'invite': {
            'invite_id': 'i1',
            'kind': 'cohost_request',
            'from': 'me',
            'status': 'pending',
            'created_at': 1,
            'expires_at': 61000,
          },
        }),
      ],
      _ => null,
    };
    final room = await connectTo(server);
    final id = await room.cohost.request(message: 'let me in');
    expect(id, 'i1');
    expect(
      FakeServer.payload(server.of('invite.create').single),
      {'kind': 'cohost_request', 'message': 'let me in'},
    );
    expect(room.cohost.invites.value.keys, ['i1']);
    await room.disconnect();
  });
}
