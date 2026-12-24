import 'package:allez/allez.dart';
import 'package:allez/src/core/reducer.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:flutter_test/flutter_test.dart';

wire.Participant _p(String id, int idx) => wire.Participant(
  userId: id,
  idx: idx,
  name: id,
  role: wire.Role.audience,
  media: const wire.MediaFlags(cam: false, mic: false),
  tracks: const [],
  joinedAt: 1,
);

wire.Track _t(String id, String owner) => wire.Track(
  trackId: id,
  owner: owner,
  kind: wire.TrackKind.video,
  source: 'camera',
  paused: false,
);

wire.RoomJoinResult _join({
  required List<wire.Participant> participants,
  List<wire.Track> tracks = const [],
  int rev = 1,
  List<wire.Envelope>? diff,
}) => wire.RoomJoinResult(
  sessionId: 'ses',
  self: const wire.SelfInfo(
    userId: 'me',
    idx: 0,
    role: wire.Role.audience,
    caps: ['subscribe'],
  ),
  room: const wire.RoomInfo(
    id: 'r',
    status: wire.RoomStatus.live,
    policy: wire.RoomPolicy(),
  ),
  serverTime: 1,
  resumed: diff != null,
  diff: diff,
  snapshot: diff != null
      ? null
      : wire.Snapshot(
          rev: rev,
          participants: participants,
          state: const {},
          tracks: tracks,
          invites: const [],
          chatTail: const [],
        ),
);

wire.Envelope _env(String t, Map<String, dynamic> d) =>
    wire.Envelope(v: 0, t: t, ts: 1, d: d);

RoomState _start() => reduce(
  RoomState.initial,
  JoinedAction(
    _join(participants: [_p('me', 0), _p('bob', 1)], tracks: [_t('t1', 'bob')]),
  ),
).state;

void main() {
  test('peer reconnecting / reconnected toggles the flag, no leave', () {
    final s = _start();
    final away = reduce(
      s,
      const ServerEventAction(
        'participant.reconnecting',
        wire.ParticipantRefEvent(userId: 'bob', rev: 2),
      ),
    );
    expect(away.state.participants['bob']!.reconnecting, isTrue);
    expect(away.events.single, isA<ParticipantReconnecting>());

    final back = reduce(
      away.state,
      const ServerEventAction(
        'participant.reconnected',
        wire.ParticipantRefEvent(userId: 'bob', rev: 3),
      ),
    );
    expect(back.state.participants['bob']!.reconnecting, isFalse);
    expect(back.events.single, isA<ParticipantReconnected>());
    expect(back.state.revision, 3);
  });

  test('our own drop: reconnecting state, emitted once', () {
    final r1 = reduce(_start(), const ReconnectingAction());
    expect(r1.state.connection, LiveConnectionState.reconnecting);
    expect(r1.events.single, isA<ConnectionStateChanged>());
    expect(reduce(r1.state, const ReconnectingAction()).events, isEmpty);
  });

  test('resume applies the diff in order on top of the old state', () {
    final away = reduce(_start(), const ReconnectingAction()).state;
    final r = reduce(
      away,
      JoinedAction(
        _join(
          participants: const [],
          diff: [
            _env('participant.reconnecting', {'user_id': 'me', 'rev': 2}),
            _env('track.unpublished', {
              'track_id': 't1',
              'reason': 'left',
              'rev': 3,
            }),
            _env('participant.joined', {
              'participant': _p('carol', 2).toJson(),
              'rev': 4,
            }),
            _env('participant.reconnected', {'user_id': 'me', 'rev': 5}),
          ],
        ),
      ),
    );
    expect(r.state.connection, LiveConnectionState.connected);
    expect(r.state.revision, 5);
    expect(r.state.tracks, isEmpty);
    expect(r.state.participants.keys, containsAll(['me', 'bob', 'carol']));
    expect(
      r.events.map((e) => e.runtimeType),
      [
        ConnectionStateChanged,
        TrackUnpublished,
        ParticipantJoined,
      ],
      reason: 'own reconnecting/reconnected are not reported as peer events',
    );
  });

  test('snapshot after reconnect is rebased into the events missed', () {
    final away = reduce(_start(), const ReconnectingAction()).state;
    final r = reduce(
      away,
      JoinedAction(
        _join(
          participants: [_p('me', 0), _p('carol', 2)],
          tracks: [_t('t2', 'carol')],
          rev: 9,
        ),
      ),
    );
    expect(r.state.revision, 9);
    final kinds = r.events.map((e) => e.runtimeType).toList();
    expect(kinds.first, ConnectionStateChanged);
    expect(
      kinds.skip(1),
      containsAll([
        TrackUnpublished,
        ParticipantLeft,
        ParticipantJoined,
        TrackPublished,
      ]),
    );
    expect(
      r.events.whereType<ParticipantLeft>().single.participant.id,
      'bob',
    );
  });
}
