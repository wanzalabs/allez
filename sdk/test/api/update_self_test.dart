import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

void main() {
  test(
    'updateSelf sends what you give, and everyone sees the change',
    () async {
      final server = FakeServer();
      final room = await connectTo(server);
      final events = <RoomEvent>[];
      room.events.listen(events.add);
      final me = room.state.value.selfId!;
      expect(room.state.value.participants[me]!.meta, isEmpty);

      var rev = 4;
      server.handler = (env) => env['t'] == 'participant.update'
          ? [
              Push('participant.updated', {
                'user_id': me,
                'changes': env['d'],
                'rev': ++rev,
              }),
              Reply('ok', {}),
            ]
          : null;
      await room.local.updateSelf(name: 'Sara');
      await room.local.updateSelf(meta: {'avatar': 'a.png'});
      await until(() => events.whereType<ParticipantUpdated>().length == 2);

      expect(server.of('participant.update').map(FakeServer.payload), [
        {'name': 'Sara'},
        {
          'meta': {'avatar': 'a.png'},
        },
      ]);
      final now = room.state.value.participants[me]!;
      expect((now.name, now.meta['avatar']), ('Sara', 'a.png'));
      expect(room.revision, 6);
      expect(events.whereType<ParticipantUpdated>().last.participant, now);
      await room.disconnect();
    },
  );

  test('a refusal is thrown', () async {
    final server = FakeServer();
    final room = await connectTo(server);
    server.handler = (env) => env['t'] == 'participant.update'
        ? [
            Reply('error', {
              'code': 'forbidden',
              'message': 'missing capability self:update',
            }),
          ]
        : null;
    await expectLater(
      room.local.updateSelf(name: 'x'),
      throwsA(
        isA<ServerException>().having((e) => e.isForbidden, 'forbidden', true),
      ),
    );
    await room.disconnect();
  });
}
