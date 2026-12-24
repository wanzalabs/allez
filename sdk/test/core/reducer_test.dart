import 'package:allez/allez.dart';
import 'package:allez/src/core/reducer.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:flutter_test/flutter_test.dart';

wire.Participant _p(String id, int idx, wire.Role role) => wire.Participant(
  userId: id,
  idx: idx,
  name: id,
  role: role,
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
  orientation: wire.Orientation.portrait,
);

wire.RoomJoinResult _joined({List<wire.Track> tracks = const []}) =>
    wire.RoomJoinResult(
      sessionId: 's',
      self: const wire.SelfInfo(
        userId: 'me',
        idx: 1,
        role: wire.Role.audience,
        caps: ['subscribe'],
      ),
      room: const wire.RoomInfo(
        id: 'r1',
        status: wire.RoomStatus.live,
        policy: wire.RoomPolicy(),
      ),
      serverTime: 1,
      resumed: false,
      snapshot: wire.Snapshot(
        rev: 3,
        participants: [
          _p('host', 0, wire.Role.host),
          _p('me', 1, wire.Role.audience),
        ],
        state: const {},
        tracks: tracks,
        invites: const [],
        chatTail: const [],
      ),
    );

void main() {
  test('join builds state and announces existing remote tracks', () {
    final r = reduce(
      RoomState.initial,
      JoinedAction(_joined(tracks: [_t('t1', 'host')])),
    );
    expect(r.state.connection, LiveConnectionState.connected);
    expect(r.state.selfId, 'me');
    expect(r.state.participants.keys, containsAll(['host', 'me']));
    expect(r.state.participants['host']!.role, LiveRole.host);
    expect(r.state.revision, 3);
    expect(r.events.whereType<TrackPublished>().single.track.id, 't1');
    expect(r.state.tracks['t1']!.landscape, isFalse);
  });

  test('events update state immutably and emit typed events', () {
    final start = reduce(RoomState.initial, JoinedAction(_joined())).state;

    final joined = reduce(
      start,
      ServerEventAction(
        'participant.joined',
        wire.ParticipantJoinedEvent(
          participant: _p('bob', 2, wire.Role.cohost),
          rev: 4,
        ),
      ),
    );
    expect(
      start.participants.containsKey('bob'),
      isFalse,
      reason: 'input untouched',
    );
    expect(joined.state.participants['bob']!.role, LiveRole.cohost);
    expect(joined.events.single, isA<ParticipantJoined>());

    final published = reduce(
      joined.state,
      ServerEventAction(
        'track.published',
        wire.TrackPublishedEvent(track: _t('t9', 'bob'), rev: 5),
      ),
    );
    expect((published.events.single as TrackPublished).track.ownerId, 'bob');

    final gone = reduce(
      published.state,
      const ServerEventAction(
        'track.unpublished',
        wire.TrackUnpublishedEvent(
          trackId: 't9',
          reason: wire.TrackUnpublishedEventReason.left,
          rev: 6,
        ),
      ),
    );
    expect(gone.state.tracks, isEmpty);
    expect((gone.events.single as TrackUnpublished).track.id, 't9');

    final left = reduce(
      gone.state,
      const ServerEventAction(
        'participant.left',
        wire.ParticipantLeftEvent(
          userId: 'bob',
          reason: wire.ParticipantLeftEventReason.leave,
          rev: 7,
        ),
      ),
    );
    expect(left.state.participants.containsKey('bob'), isFalse);
    expect((left.events.single as ParticipantLeft).participant.id, 'bob');
    expect(left.state.revision, 7);
  });

  test('own tracks are not announced as remote', () {
    final start = reduce(RoomState.initial, JoinedAction(_joined())).state;
    final r = reduce(
      start,
      ServerEventAction(
        'track.published',
        wire.TrackPublishedEvent(track: _t('mine', 'me'), rev: 4),
      ),
    );
    expect(r.state.tracks.containsKey('mine'), isTrue);
    expect(r.events, isEmpty);
  });

  test('unknown or stale events are ignored safely', () {
    final start = reduce(RoomState.initial, JoinedAction(_joined())).state;
    final r = reduce(
      start,
      const ServerEventAction(
        'participant.left',
        wire.ParticipantLeftEvent(
          userId: 'ghost',
          reason: wire.ParticipantLeftEventReason.timeout,
          rev: 9,
        ),
      ),
    );
    expect(r.events, isEmpty);
    expect(r.state.participants.length, 2);
    expect(
      reduce(start, const ServerEventAction('x.unknown', Object())).events,
      isEmpty,
    );
  });

  test('disconnect', () {
    final r = reduce(RoomState.initial, const DisconnectedAction('bye'));
    expect(r.state.connection, LiveConnectionState.disconnected);
    expect((r.events.single as ConnectionStateChanged).reason, 'bye');
  });
}
