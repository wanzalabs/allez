import 'dart:convert';

import 'package:allez/allez.dart';
import 'package:allez/src/api/data_history.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/data/cbor.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

DataSample sample(String from, int seq, int ts) => DataSample(
  from: from,
  seq: seq,
  ts: DateTime.fromMillisecondsSinceEpoch(ts),
  payload: {'n': seq},
);

/// A room port with one other participant, `a` (idx 1), and a frame
/// capture time the test sets.
final class _Port implements RoomPort {
  int? frameMs;

  @override
  final state = ValueNotifier(
    const RoomState(
      connection: LiveConnectionState.connected,
      participants: {
        'a': LiveParticipant(
          id: 'a',
          index: 1,
          name: 'a',
          role: LiveRole.audience,
        ),
      },
    ),
  );

  @override
  final clock = ServerClock();

  @override
  Future<int?> frameCaptureMs(String trackId) async => frameMs;

  @override
  SignalClient? get signal => null;

  @override
  MediaEngine? get media => null;

  @override
  Future<void> untilConnected(Duration timeout) async {}

  @override
  void applyChatHistory(List<wire.ChatMessage> older) {}
}

void main() {
  test("history picks each publisher's newest sample at or before", () {
    final h = DataHistory()
      ..add(sample('a', 1, 1000))
      ..add(sample('a', 2, 2000))
      ..add(sample('a', 3, 3000))
      ..add(sample('b', 7, 2500));
    expect(h.at(2400).map((k, v) => MapEntry(k, v.seq)), {'a': 2});
    expect(h.at(2600).map((k, v) => MapEntry(k, v.seq)), {'a': 2, 'b': 7});
    expect(h.at(500), isEmpty, reason: 'nothing captured yet');
    h.remove('b');
    expect(h.at(9000).keys, ['a']);
  });

  test('history keeps 10 s from the newest', () {
    final h = DataHistory()
      ..add(sample('a', 1, 0))
      ..add(sample('a', 2, 11000));
    expect(h.at(5000), isEmpty, reason: 'the 0 ms sample is gone');
  });

  test('atFrame follows the frame on screen; latest while unknown', () async {
    final port = _Port();
    final data = RoomData(port);
    final rows = [
      for (final (seq, ts) in [(1, 1000), (2, 2000), (3, 3000)])
        [
          1,
          seq,
          ts,
          {'n': seq},
        ],
    ];
    await data.onJoined({
      'hr': base64.encode(Cbor.encode([0, 'batch', 0, 3000, rows])),
    }, null);
    expect(
      (await data.atFrame('hr', 'video-1'))['a']!.seq,
      3,
      reason: 'latest',
    );
    port.frameMs = 2100;
    expect((await data.atFrame('hr', 'video-1'))['a']!.seq, 2);
    data.dispose();
  });
}
