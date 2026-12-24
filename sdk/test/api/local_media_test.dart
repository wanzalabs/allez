import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_capture.dart';
import '../support/fake_server.dart';

/// A publisher: every join reply grants publishing; [script] answers the
/// rest. The server already reports our track `track` (unpaused).
Future<(LiveRoom, List<FakeMedia>)> publisher(
  FakeServer server,
  Handler Function() script,
) async {
  final join = server.joinReply();
  (join['self'] as Map)['caps'] = ['subscribe', 'publish:video'];
  (join['snapshot'] as Map)['tracks'] = [ownTrack(paused: false)['track']];
  server.handler = (env) =>
      env['t'] == 'room.join' ? [Reply('ok', join)] : script()(env);
  final engines = <FakeMedia>[];
  final room = await connectTo(
    server,
    engines: engines,
    capture: FakeCapture(),
  );
  return (room, engines);
}

Map<String, dynamic> ownTrack({required bool paused, int rev = 5}) => {
  'track': {
    'track_id': 'track', // FakeMedia.publish always returns this id
    'owner': 'me',
    'kind': 'video',
    'source': 'camera',
    'paused': paused,
  },
  'rev': rev,
};

void main() {
  late FakeServer server;
  late Handler script;

  setUp(() {
    server = FakeServer();
    script = (_) => null;
  });

  void push(List<Out> frames) {
    final previous = script;
    script = (env) => env['t'] == 'test.push' ? frames : previous(env);
    server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
  }

  test('a track the server started paused (we are muted) is adopted', () async {
    final (room, engines) = await publisher(server, () => script);
    // The server's track.published can arrive before publish returns.
    push([Push('track.published', ownTrack(paused: true))]);
    await until(() => room.state.value.tracks['track']!.paused);

    await room.local.publishCamera();
    expect(room.local.cameraEnabled, isFalse);
    expect(engines.last.pausedLocally['track'], isTrue);
    await room.disconnect();
  });

  test('switching on asks the server first; a refusal keeps it off', () async {
    final (room, engines) = await publisher(server, () => script);
    await room.local.publishCamera();
    expect(room.local.cameraEnabled, isTrue);

    // A moderator's mute can reach us only as track.updated (e.g. in a
    // resume diff, without media.muted being handled live).
    push([
      Push('track.updated', {'track_id': 'track', 'paused': true, 'rev': 6}),
    ]);
    await until(() => !room.local.cameraEnabled);
    expect(engines.last.pausedLocally['track'], isTrue);

    script = (env) => env['t'] == 'media.resume'
        ? [
            Reply('error', {
              'code': 'forbidden',
              'message': 'muted by a moderator',
              'reason': 'muted_by_moderator',
            }),
          ]
        : null;
    await expectLater(
      room.local.setCameraEnabled(enabled: true),
      throwsA(
        isA<ServerException>().having(
          (e) => e.reason,
          'reason',
          'muted_by_moderator',
        ),
      ),
    );
    expect(room.local.cameraEnabled, isFalse);
    expect(engines.last.pausedLocally['track'], isTrue, reason: 'stays off');

    script = (env) => env['t'] == 'media.resume'
        ? [
            Push('track.updated', {
              'track_id': 'track',
              'paused': false,
              'rev': 7,
            }),
            Reply('ok', {}),
          ]
        : null;
    await room.local.setCameraEnabled(enabled: true);
    expect(room.local.cameraEnabled, isTrue);
    expect(engines.last.pausedLocally['track'], isFalse);
    await room.disconnect();
  });

  test('switching off is local first; republish keeps it off', () async {
    final (room, engines) = await publisher(server, () => script);
    await room.local.publishCamera();
    script = (env) => env['t'] == 'media.pause' ? [Reply('ok', {})] : null;
    await room.local.setCameraEnabled(enabled: false);
    expect(engines.last.pausedLocally['track'], isTrue);
    expect(FakeServer.payload(server.of('media.pause').single), {
      'track_id': 'track',
    });

    server.conns.last.drop(); // network loss: reconnect and republish
    await until(() => engines.length == 2 && engines.last.published.isNotEmpty);
    expect(engines.last.published.single, (
      source: 'camera',
      paused: true,
      simulcast: true,
    ));
    expect(room.local.cameraEnabled, isFalse);
    await room.disconnect();
  });

  test('stopCamera tells the server, then releases the capture', () async {
    final (room, engines) = await publisher(server, () => script);
    await room.local.publishCamera();
    script = (env) => env['t'] == 'media.unpublish' ? [Reply('ok', {})] : null;
    await room.local.stopCamera();
    expect(FakeServer.payload(server.of('media.unpublish').single), {
      'track_id': 'track',
    });
    expect(engines.last.unpublished, ['track']);
    expect(room.local.publishedTrackIds, isEmpty);
    expect(room.local.camera.value, isNull);

    // Already gone on the server: still released locally.
    await room.local.publishCamera();
    script = (env) => env['t'] == 'media.unpublish'
        ? [
            Reply('error', {'code': 'not_found', 'message': 'unknown track'}),
          ]
        : null;
    await room.local.stopCamera();
    expect(room.local.publishedTrackIds, isEmpty);
    await room.disconnect();
  });
}
