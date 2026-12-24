import 'package:allez/allez.dart';
import 'package:allez/src/core/reducer.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:flutter_test/flutter_test.dart';

wire.ChatMessage _m(String id, int rev) =>
    wire.ChatMessage(messageId: id, from: 'bob', text: id, ts: 1, rev: rev);

wire.RoomJoinResult _join({
  List<wire.ChatMessage> chat = const [],
  Map<String, wire.StateEntry> state = const {},
}) => wire.RoomJoinResult(
  sessionId: 's',
  self: const wire.SelfInfo(
    userId: 'me',
    idx: 0,
    role: wire.Role.host,
    caps: ['subscribe'],
  ),
  room: const wire.RoomInfo(
    id: 'r',
    status: wire.RoomStatus.live,
    policy: wire.RoomPolicy(),
  ),
  serverTime: 1,
  resumed: false,
  snapshot: wire.Snapshot(
    rev: 10,
    participants: const [],
    state: state,
    tracks: const [],
    invites: const [],
    chatTail: chat,
  ),
);

void main() {
  test('first join takes state and chat from the snapshot silently', () {
    final r = reduce(
      RoomState.initial,
      JoinedAction(
        _join(
          chat: [_m('a', 1)],
          state: {
            'k': const wire.StateEntry(value: 1, rev: 3, by: 'me'),
          },
        ),
      ),
    );
    expect(r.state.chat.single.id, 'a');
    expect(r.state.shared['k']!.revision, 3);
    expect(r.events.whereType<ChatMessageReceived>(), isEmpty);
    expect(r.events.whereType<SharedStateChanged>(), isEmpty);
  });

  test('rejoin snapshot reports only unseen messages and changed keys', () {
    final before = reduce(
      RoomState.initial,
      JoinedAction(
        _join(
          chat: [_m('a', 1), _m('b', 2)],
          state: {
            'same': const wire.StateEntry(value: 1, rev: 3, by: 'me'),
            'gone': const wire.StateEntry(value: 1, rev: 4, by: 'me'),
          },
        ),
      ),
    ).state;
    final away = reduce(before, const ReconnectingAction()).state;

    // 'a' fell out of the server's tail; 'c' is new.
    final r = reduce(
      away,
      JoinedAction(
        _join(
          chat: [_m('b', 2), _m('c', 5)],
          state: {
            'same': const wire.StateEntry(value: 1, rev: 3, by: 'me'),
            'new': const wire.StateEntry(value: 2, rev: 6, by: 'bob'),
          },
        ),
      ),
    );
    expect(
      r.events.whereType<ChatMessageReceived>().map((e) => e.message.id),
      ['c'],
    );
    expect(
      r.events.whereType<ChatMessageDeleted>(),
      isEmpty,
      reason: 'falling out of the tail is not a delete',
    );
    final changed = {
      for (final e in r.events.whereType<SharedStateChanged>())
        e.key: e.entry?.value,
    };
    expect(changed, {'new': 2, 'gone': null});
  });

  test('chat is capped and cleared', () {
    var s = reduce(RoomState.initial, JoinedAction(_join())).state;
    for (var i = 0; i < RoomState.maxChat + 5; i++) {
      s = reduce(
        s,
        ServerEventAction(wire.MessageTypes.chatMessage, _m('m$i', 11 + i)),
      ).state;
    }
    expect(s.chat.length, RoomState.maxChat);
    expect(s.chat.first.id, 'm5');
    final cleared = reduce(
      s,
      const ServerEventAction(
        'chat.cleared',
        wire.ChatClearedEvent(by: 'host', rev: 999),
      ),
    );
    expect(cleared.state.chat, isEmpty);
    expect(cleared.state.revision, 999);
  });
}
