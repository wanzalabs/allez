import 'dart:convert';

import 'package:allez/allez.dart';
import 'package:allez/src/signaling/signal_client.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

void main() {
  late FakeServer server;
  late List<FakeMedia> engines;

  setUp(() {
    server = FakeServer();
    engines = [];
  });

  test(
    'a dropped connection reconnects with resume and rebuilds media',
    () async {
      final room = await connectTo(server, engines: engines);
      final states = <LiveConnectionState>[];
      room.events.listen((e) {
        if (e is ConnectionStateChanged) states.add(e.state);
      });
      expect(engines.single.started, 1);
      final deviceId = FakeServer.payload(
        server.of('room.join').single,
      )['device_id'];

      server.conns.single.drop(); // network loss, no close code
      await until(
        () =>
            server.of('room.join').length == 2 &&
            room.state.value.connection == LiveConnectionState.connected,
      );

      final rejoin = FakeServer.payload(server.of('room.join').last);
      expect(rejoin['resume'], {'session_id': 'ses-1', 'rev': 4});
      expect(rejoin['device_id'], deviceId, reason: 'same device id');
      expect(states, [
        LiveConnectionState.reconnecting,
        LiveConnectionState.connected,
      ]);
      expect(engines.length, 2, reason: 'a new media engine per connection');
      expect(engines.first.disposed, 1, reason: 'the old engine is disposed');
      await room.disconnect();
    },
  );

  test('a fatal close (replaced) does not reconnect', () async {
    final room = await connectTo(server);
    server.conns.single.drop(4009);
    await until(
      () => room.state.value.connection == LiveConnectionState.disconnected,
    );
    await Future<void>.delayed(const Duration(milliseconds: 600));
    expect(server.of('room.join').length, 1, reason: 'no reconnect attempt');
  });

  test('disconnect() leaves and never reconnects', () async {
    final room = await connectTo(server);
    await room.disconnect();
    expect(server.of('room.leave'), isNotEmpty);
    await Future<void>.delayed(const Duration(milliseconds: 600));
    expect(server.of('room.join').length, 1);
  });

  test('renews the token ~60 s before it expires', () async {
    String jwt(int exp) {
      String part(Map<String, dynamic> m) =>
          base64Url.encode(utf8.encode(jsonEncode(m))).replaceAll('=', '');
      return '${part({'alg': 'HS256'})}.${part({'exp': exp})}.sig';
    }

    final soon = DateTime.now().millisecondsSinceEpoch ~/ 1000 + 61;
    var issued = 0;
    final room = await LiveRoom.connect(
      url: Uri.parse('ws://test'),
      tokenProvider: () async => issued++ == 0 ? jwt(soon) : jwt(soon + 3600),
      connector: server.connect,
      mediaEngine: (SignalClient _) => FakeMedia(),
      pingInterval: const Duration(seconds: 30),
    );
    await until(() => server.of('auth.renew').isNotEmpty);
    expect(
      FakeServer.payload(server.of('auth.renew').first)['token'],
      jwt(soon + 3600),
    );
    await room.disconnect();
  });
}
