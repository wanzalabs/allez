import 'package:allez/allez.dart';
import 'package:allez/src/ui/on_camera.dart';
import 'package:flutter_test/flutter_test.dart';

LiveParticipant person(String id, int index, LiveRole role) =>
    LiveParticipant(id: id, index: index, name: id, role: role);

LiveTrack track(
  String id,
  String owner,
  LiveTrackKind kind,
  String source, {
  bool paused = false,
}) => LiveTrack(
  id: id,
  ownerId: owner,
  kind: kind,
  source: source,
  paused: paused,
);

void main() {
  final s = RoomState(
    connection: LiveConnectionState.connected,
    selfId: 'me',
    participants: {
      'me': person('me', 0, LiveRole.audience),
      'guest': person('guest', 3, LiveRole.cohost),
      'early': person('early', 1, LiveRole.cohost),
      'host': person('host', 2, LiveRole.host),
      'watcher': person('watcher', 4, LiveRole.audience),
      'singer': person('singer', 5, LiveRole.audience),
    },
    tracks: {
      'v1': track('v1', 'host', LiveTrackKind.video, 'camera'),
      'a1': track(
        'a1',
        'host',
        LiveTrackKind.audio,
        'microphone',
        paused: true,
      ),
      'a2': track('a2', 'singer', LiveTrackKind.audio, 'microphone'),
    },
  );

  test('who is on camera: hosts first, then join order', () {
    expect(onCamera(s).map((p) => p.id), ['host', 'early', 'guest', 'singer']);
    expect(
      onCamera(s, includeSelf: false).map((p) => p.id),
      isNot(contains('me')),
    );
  });

  test('camera and microphone state', () {
    expect(cameraOf(s, 'host')?.id, 'v1');
    expect(cameraOf(s, 'guest'), isNull);
    expect(micOffOf(s, 'host'), isTrue, reason: 'paused');
    expect(micOffOf(s, 'guest'), isTrue, reason: 'not published');
    expect(micOffOf(s, 'singer'), isFalse);
  });

  test('columns fit the count and the box', () {
    expect(columnsFor(1, 0.5), 1);
    expect(columnsFor(2, 0.5), 1, reason: 'portrait: stacked');
    expect(columnsFor(2, 1.8), 2, reason: 'landscape: side by side');
    expect(columnsFor(4, 0.5), 2);
    expect(columnsFor(6, 1.8), 3);
    expect(columnsFor(9, 0.56), 3);
  });

  test('initials', () {
    expect(InitialsPlaceholder.initials('Abebe Bikila'), 'AB');
    expect(InitialsPlaceholder.initials('  ruth '), 'R');
    expect(InitialsPlaceholder.initials(''), '?');
  });
}
