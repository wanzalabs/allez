import 'dart:convert';

import 'package:live_class/session/backend.dart';
import 'package:live_class/session/class_session.dart';
import 'package:allez/allez.dart';

// The SDK's own fake server: a real room, without a network.
import '../../../../sdk/test/support/fake_server.dart';

export '../../../../sdk/test/support/fake_server.dart'
    show FakeServer, Push, Reply, until;

const info = ClassInfo(
  id: 'strength',
  title: 'Strength & Conditioning',
  coach: 'Darren',
  time: '18:00',
  minutes: 45,
  live: true,
  people: 0,
);

/// Knows one person who left.
class FakeBackend extends Backend {
  final asked = <String>[];

  @override
  Future<String> nameOf(String userId) async {
    asked.add(userId);
    if (userId == 'gone') return 'Aoife B.';
    throw const BackendException('no_such_user');
  }
}

/// A class in which we are the coach, or a member who trains, together with
/// [others], after more [hosts].
class FakeClass {
  FakeClass._(this.server, this.backend);

  static Future<FakeClass> open({
    bool coach = true,
    List<String> hosts = const [],
    List<String> others = const [],
  }) async {
    final made = FakeClass._(FakeServer(), FakeBackend());
    made.server.handler = (env) => made._answer(env, coach, hosts, others);
    made.session = ClassSession(
      info,
      await connectTo(made.server),
      made.backend,
    );
    return made;
  }

  final FakeServer server;
  final FakeBackend backend;
  late final ClassSession session;
  var _rev = 4;

  /// [name] sends something, or has it but switched it off ([paused]).
  void publish(String name, {required String source, bool paused = false}) =>
      server.conns.last.send(
        jsonEncode({
          'v': 0,
          't': 'test.publish',
          'ts': 1,
          'd': {'of': name, 'source': source, 'paused': paused},
        }),
      );

  /// A host picks a layout in the Studio.
  void setScene(Scene scene) => server.conns.last.send(
    jsonEncode({
      'v': 0,
      't': 'state.set',
      'id': 'studio',
      'ts': 1,
      'd': {'key': sceneKey, 'value': scene.toJson()},
    }),
  );

  List<Out>? _answer(
    Map<String, dynamic> env,
    bool coach,
    List<String> hosts,
    List<String> others,
  ) {
    final d = FakeServer.payload(env);
    switch (env['t']) {
      case 'room.join':
        final reply = server.joinReply(role: coach ? 'host' : 'cohost');
        final people = (reply['snapshot'] as Map)['participants'] as List;
        for (final (i, name) in [...hosts, ...others].indexed) {
          people.add({
            'user_id': name,
            'idx': i + 1,
            'name': name,
            'role': i < hosts.length ? 'host' : 'cohost',
            'media': {'cam': false, 'mic': false},
            'tracks': <String>[],
            'joined_at': 1,
          });
        }
        return [Reply('ok', reply)];
      case 'test.publish':
        return [
          Push('track.published', {
            'track': {
              'track_id': '${d['source']}-${d['of']}',
              'owner': d['of'],
              'kind': d['source'] == 'microphone' ? 'audio' : 'video',
              'source': d['source'],
              'paused': d['paused'],
            },
            'rev': ++_rev,
          }),
        ];
      case 'test.ask':
        return [
          Push('media.unmute_asked', {'kind': 'audio', 'by': d['by']}),
        ];
      case 'state.set':
        final rev = ++_rev;
        return [
          Reply('ok', {'rev': rev}),
          Push('state.changed', {
            'key': d['key'],
            'value': d['value'],
            'rev': rev,
            'room_rev': rev,
            'by': 'me',
          }),
        ];
      case 'data.open':
        return [
          Reply('ok', {'track_id': 'd_1', 'topic_id': 0}),
        ];
      case 'data.subscribe':
        return [
          Reply('ok', {'topic_id': 0}),
        ];
      case 'media.mute' || 'media.mute_all' || 'media.ask_unmute':
        return [Reply('ok', {})];
      case 'chat.send' || 'data.send' || 'data.unsubscribe':
        return [Reply('ok', {})];
    }
    return null;
  }
}
