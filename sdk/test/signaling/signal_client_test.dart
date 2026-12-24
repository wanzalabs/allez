import 'dart:async';
import 'dart:convert';

import 'package:allez/allez.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/signaling/signal_transport.dart';
import 'package:flutter_test/flutter_test.dart';

/// Scripted transport: records what the client sends, lets the test push
/// server frames.
final class FakeTransport implements SignalTransport {
  final sent = <Map<String, dynamic>>[];
  final _incoming = StreamController<String>();
  int? _closeCode;

  void push(Map<String, dynamic> envelope) =>
      _incoming.add(jsonEncode(envelope));

  void serverClose(int code) {
    _closeCode = code;
    unawaited(_incoming.close());
  }

  @override
  Stream<String> get incoming => _incoming.stream;

  @override
  void send(String frame) =>
      sent.add((jsonDecode(frame) as Map).cast<String, dynamic>());

  @override
  int? get closeCode => _closeCode;

  @override
  Future<void> close([int code = 4000]) async {
    _closeCode = code;
    if (!_incoming.isClosed) await _incoming.close();
  }
}

Map<String, dynamic> _reply(String re, String t, Map<String, dynamic> d) => {
  'v': 0,
  't': t,
  're': re,
  'ts': 1,
  'd': d,
};

void main() {
  late FakeTransport transport;
  late SignalClient client;

  setUp(() {
    transport = FakeTransport();
    client = SignalClient(
      transport,
      requestTimeout: const Duration(milliseconds: 200),
    );
  });

  test('correlates replies by id and decodes the typed result', () async {
    final pong = client.request<wire.PongResult>('ping', {'t0': 5});
    final sent = transport.sent.single;
    expect(sent['t'], 'ping');
    expect(sent['id'], startsWith('c-'));
    transport.push(
      _reply(sent['id'] as String, 'pong', {'t0': 5, 't1': 6, 't2': 7}),
    );
    expect((await pong).t2, 7);
  });

  test('server errors become ServerException with the protocol code', () async {
    final call = client.request<wire.TrackRef>('media.produce', {});
    transport.push(
      _reply(transport.sent.single['id'] as String, 'error', {
        'code': 'forbidden',
        'message': 'missing capability publish:video',
      }),
    );
    await expectLater(
      call,
      throwsA(
        isA<ServerException>().having(
          (e) => e.isForbidden,
          'forbidden',
          isTrue,
        ),
      ),
    );
  });

  test('times out', () async {
    await expectLater(
      client.request<wire.Empty>('room.leave', {}),
      throwsA(isA<RequestTimeoutException>()),
    );
  });

  test('decodes server events and skips unknown types', () async {
    final next = client.messages.first;
    transport
      ..push({
        'v': 0,
        't': 'brand.new_event',
        'ts': 1,
        'd': <String, dynamic>{},
      })
      ..push({
        'v': 0,
        't': 'room.counts',
        'ts': 1,
        'd': {'viewers': 12, 'cohosts': 1},
      });
    final msg = await next;
    expect(msg.type, 'room.counts');
    expect((msg.payload as wire.RoomCounts).viewers, 12);
  });

  test('close fails pending requests and reports the code', () async {
    final pending = client.request<wire.Empty>('room.leave', {});
    transport.serverClose(4003);
    await expectLater(
      pending,
      throwsA(
        isA<ConnectionException>().having((e) => e.closeCode, 'code', 4003),
      ),
    );
    expect(await client.closed, 4003);
    await expectLater(
      client.request<wire.Empty>('ping', {'t0': 1}),
      throwsA(isA<NotConnectedException>()),
    );
  });
}
