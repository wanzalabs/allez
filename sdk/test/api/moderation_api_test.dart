import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

/// Push [frames] to the client when it sends `test.push`.
void pushOnRequest(FakeServer server, List<Out> frames) {
  server.handler = (env) => env['t'] == 'test.push' ? frames : null;
  server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
}

void main() {
  late FakeServer server;

  setUp(() => server = FakeServer());

  test(
    'track.updated carries orientation changes (media.set_orientation)',
    () async {
      final room = await connectTo(server);
      final events = <RoomEvent>[];
      room.events.listen(events.add);
      pushOnRequest(server, [
        Push('track.published', {
          'track': {
            'track_id': 't1',
            'owner': 'me',
            'kind': 'video',
            'source': 'camera',
            'paused': false,
            'orientation': 'portrait',
          },
          'rev': 5,
        }),
        Push('track.updated', {
          'track_id': 't1',
          'orientation': 'landscape',
          'rev': 6,
        }),
        // The same again: nothing new.
        Push('track.updated', {
          'track_id': 't1',
          'orientation': 'landscape',
          'rev': 7,
        }),
      ]);
      await until(() => room.state.value.revision == 7);
      final t = room.state.value.tracks['t1']!;
      expect((t.landscape, t.paused), (true, false));
      expect(events.whereType<TrackUpdated>().single.track.landscape, isTrue);
      await room.disconnect();
    },
  );

  test('track.updated updates the track; media.muted is an event', () async {
    final room = await connectTo(server);
    final events = <RoomEvent>[];
    room.events.listen(events.add);
    pushOnRequest(server, [
      Push('track.published', {
        'track': {
          'track_id': 't1',
          'owner': 'me', // own track: no auto-subscribe on the fake media
          'kind': 'video',
          'source': 'camera',
          'paused': false,
        },
        'rev': 5,
      }),
      Push('track.updated', {'track_id': 't1', 'paused': true, 'rev': 6}),
      Push('media.muted', {
        'kind': 'audio',
        'by': 'host',
        'allow_unmute': false,
      }),
      Push('media.unmute_allowed', {'kind': 'audio'}),
      Push('media.unmute_asked', {'kind': 'audio', 'by': 'h'}),
    ]);
    await until(() => events.whereType<UnmuteAsked>().isNotEmpty);
    expect(events.whereType<UnmuteAllowed>(), hasLength(1));
    expect(events.whereType<UnmuteAsked>().single.by, 'h');
    expect(room.state.value.tracks['t1']!.paused, isTrue);
    expect(room.state.value.revision, 6);
    expect(events.whereType<TrackUpdated>().single.track.paused, isTrue);
    final muted = events.whereType<MutedByModerator>().single;
    expect(
      (muted.kind, muted.by, muted.allowUnmute),
      (
        LiveTrackKind.audio,
        'host',
        false,
      ),
    );
    await room.disconnect();
  });

  for (final (name, frame, reason) in [
    (
      'room.kicked',
      Push('room.kicked', {'reason': 'spam', 'ban_until': 1700000000000}),
      'kicked',
    ),
    ('room.ended', Push('room.ended', {'reason': 'host_ended'}), 'room ended'),
  ]) {
    test('$name is terminal even if the close frame is lost', () async {
      final room = await connectTo(server);
      final events = <RoomEvent>[];
      room.events.listen(events.add);
      pushOnRequest(server, [frame, Drop()]);
      await until(
        () => room.state.value.connection == LiveConnectionState.disconnected,
      );
      await Future<void>.delayed(const Duration(milliseconds: 600));
      expect(server.conns, hasLength(1), reason: 'no reconnect');
      expect(server.of('room.leave'), isEmpty, reason: 'nothing to leave');
      final terminal = events.firstWhere((e) => e is Kicked || e is RoomEnded);
      final closed = events.whereType<ConnectionStateChanged>().last;
      expect(events.indexOf(terminal), lessThan(events.indexOf(closed)));
      expect(closed.reason, reason);
      if (terminal is Kicked) {
        expect(terminal.reason, 'spam');
        expect(terminal.bannedUntil!.millisecondsSinceEpoch, 1700000000000);
      }
    });
  }

  test('moderation requests carry the protocol payloads', () async {
    final room = await connectTo(server);
    server.handler = (env) => [Reply('ok', {})];
    await room.moderation.kick(
      'v',
      reason: 'spam',
      ban: const Duration(minutes: 10),
    );
    await room.moderation.mute('v', LiveTrackKind.video, allowUnmute: true);
    await room.moderation.muteAll(LiveTrackKind.audio);
    await room.moderation.askUnmute(LiveTrackKind.audio);
    await room.moderation.askUnmute(LiveTrackKind.video, userId: 'v');
    await room.moderation.endRoom();
    expect(FakeServer.payload(server.of('participant.kick').single), {
      'user_id': 'v',
      'reason': 'spam',
      'ban_ms': 600000,
    });
    expect(FakeServer.payload(server.of('media.mute').single), {
      'user_id': 'v',
      'kind': 'video',
      'allow_unmute': true,
    });
    expect(FakeServer.payload(server.of('media.mute_all').single), {
      'kind': 'audio',
      'roles': ['cohost', 'audience'],
      'allow_unmute': false,
    });
    expect(server.of('media.ask_unmute').map(FakeServer.payload), [
      {'kind': 'audio'},
      {'kind': 'video', 'user_id': 'v'},
    ]);
    expect(server.of('room.end'), hasLength(1));
    await room.disconnect();
  });

  test('server error reasons reach the caller', () async {
    server.handler = (env) => env['t'] == 'participant.kick'
        ? [
            Reply('error', {
              'code': 'forbidden',
              'message': 'banned from this room',
              'reason': 'banned',
            }),
          ]
        : null;
    final room = await connectTo(server);
    await expectLater(
      room.moderation.kick('v'),
      throwsA(
        isA<ServerException>()
            .having((e) => e.code, 'code', ErrorCode.forbidden)
            .having((e) => e.reason, 'reason', 'banned'),
      ),
    );
    await room.disconnect();
  });

  test('our own endRoom completes though room.ended arrives first', () async {
    final room = await connectTo(server);
    server.handler = (env) => env['t'] == 'room.end'
        ? [
            Push('room.ended', {'reason': 'host_ended'}),
            Later(const Duration(milliseconds: 50), Reply('ok', {})),
          ]
        : null;
    await room.moderation.endRoom();
    await until(
      () => room.state.value.connection == LiveConnectionState.disconnected,
    );
  });

  test('accept returns the final status from InviteResult', () async {
    final room = await connectTo(server);
    server.handler = (env) => env['t'] == 'invite.respond'
        ? [
            Reply('ok', {
              'invite': {
                'invite_id': 'i1',
                'kind': 'cohost_request',
                'from': 'v',
                'status': 'failed',
                'created_at': 1,
                'expires_at': 61000,
              },
            }),
          ]
        : null;
    expect(await room.cohost.accept('i1'), LiveInviteStatus.failed);
    await room.disconnect();
  });
}
