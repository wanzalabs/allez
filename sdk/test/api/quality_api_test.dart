import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  void push(List<Out> frames) {
    final previous = server.handler;
    server.handler = (env) => switch (env['t']) {
      'test.push' => frames,
      'media.set_data_saver' => [Reply('ok', {})],
      _ => previous?.call(env),
    };
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
  }

  List<Map<String, dynamic>> savers() =>
      server.of('media.set_data_saver').map(FakeServer.payload).toList();

  test('subscription.level updates the level and emits LevelChanged', () async {
    final room = await connectTo(server);
    final events = <RoomEvent>[];
    room.events.listen(events.add);
    expect(room.quality.level.value, LiveLevel.l0);

    push([
      Push('subscription.level', {'level': 2}),
      Push('subscription.level', {'level': 2}),
      Push('subscription.level', {'level': 4}),
    ]);
    await until(() => room.quality.level.value == LiveLevel.l4);
    expect(
      events.whereType<LevelChanged>().map((e) => e.level),
      [LiveLevel.l2, LiveLevel.l4],
      reason: 'repeats are not events',
    );
    await room.disconnect();
  });

  test(
    'data saver is sent, reapplied after a reconnect, level reset',
    () async {
      server.handler = (env) =>
          env['t'] == 'media.set_data_saver' ? [Reply('ok', {})] : null;
      final room = await connectTo(server);
      await room.quality.setDataSaver(LiveLevel.l2);
      expect(savers().single, {'max_level': 2});

      push([
        Push('subscription.level', {'level': 2}),
      ]);
      await until(() => room.quality.level.value == LiveLevel.l2);

      server.conns.last.drop(); // reconnect: the server starts over
      await until(() => server.conns.length == 2 && savers().length == 2);
      expect(savers().last, {'max_level': 2});
      expect(room.quality.level.value, LiveLevel.l0);

      await room.quality.setDataSaver(LiveLevel.l0);
      expect(savers().last, {'max_level': 0});
      await room.disconnect();
    },
  );
}
