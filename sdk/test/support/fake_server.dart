import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:allez/allez.dart';
import 'package:allez/src/media/capture.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/signaling/signal_transport.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

import 'fake_capture.dart';

/// What the fake server does in response to a request.
sealed class Out {}

/// Reply to the request.
final class Reply extends Out {
  Reply(this.type, this.payload);
  final String type;
  final Map<String, dynamic> payload;
}

/// Push a server event.
final class Push extends Out {
  Push(this.type, this.payload);
  final String type;
  final Map<String, dynamic> payload;
}

/// Push a server command (carries an id the client must answer).
final class Command extends Out {
  Command(this.id, this.type, this.payload);
  final String id;
  final String type;
  final Map<String, dynamic> payload;
}

/// Drop the connection (null code = network loss).
final class Drop extends Out {
  Drop([this.code]);
  final int? code;
}

/// Send [out] after [delay] (frames spaced out as on a real network).
final class Later extends Out {
  Later(this.delay, this.out);
  final Duration delay;
  final Out out;
}

/// Custom behaviour; return null to fall back to the defaults.
typedef Handler = List<Out>? Function(Map<String, dynamic> env);

/// One scripted connection.
final class FakeConn implements SignalTransport {
  FakeConn(this.server);

  final FakeServer server;
  final _incoming = StreamController<String>();
  int? _code;

  @override
  Stream<String> get incoming => _incoming.stream;

  @override
  int? get closeCode => _code;

  void _frame(String t, Map<String, dynamic> d, {Object? re, String? id}) {
    if (_incoming.isClosed) return;
    _incoming.add(
      jsonEncode({'v': 0, 't': t, 'id': ?id, 're': ?re, 'ts': 1, 'd': d}),
    );
  }

  @override
  void send(String frame) {
    final env = jsonDecode(frame) as Map<String, dynamic>;
    server.requests.add(env);
    final outs = server.handler?.call(env) ?? server.defaults(env);
    for (final out in outs) {
      _out(out, env);
    }
  }

  void _out(Out out, Map<String, dynamic> env) {
    switch (out) {
      case Reply(:final type, :final payload):
        _frame(type, payload, re: env['id']);
      case Push(:final type, :final payload):
        _frame(type, payload);
      case Command(:final id, :final type, :final payload):
        _frame(type, payload, id: id);
      case Drop(:final code):
        drop(code);
      case Later(:final delay, :final out):
        unawaited(Future<void>.delayed(delay, () => _out(out, env)));
    }
  }

  /// The network drops (null) or the server closes with [code].
  void drop([int? code]) {
    _code = code;
    if (!_incoming.isClosed) unawaited(_incoming.close());
  }

  @override
  Future<void> close([int code = 4000]) async {
    _code ??= code;
    if (!_incoming.isClosed) await _incoming.close();
  }
}

/// A scripted Allez server for SDK tests.
final class FakeServer {
  final requests = <Map<String, dynamic>>[];
  final conns = <FakeConn>[];
  int rev = 4;
  Handler? handler;

  Future<SignalTransport> connect(Uri _) async {
    final c = FakeConn(this);
    conns.add(c);
    return c;
  }

  List<Map<String, dynamic>> of(String type) =>
      requests.where((r) => r['t'] == type).toList();

  static Map<String, dynamic> payload(Map<String, dynamic> env) =>
      (env['d'] as Map).cast<String, dynamic>();

  /// Default answers: join (snapshot), capabilities, ping, leave, renew.
  List<Out> defaults(Map<String, dynamic> env) => switch (env['t']) {
    'room.join' => [Reply('ok', joinReply())],
    'media.capabilities' => [
      Reply('ok', {'router_rtp_capabilities': <String, dynamic>{}}),
    ],
    'ping' => [
      Reply('pong', {'t0': payload(env)['t0'], 't1': 1, 't2': 1}),
    ],
    'room.leave' => [Reply('ok', {})],
    'auth.renew' => [
      Reply('ok', {'exp': 4000000000}),
    ],
    _ => [],
  };

  Map<String, dynamic> joinReply({String role = 'host'}) => {
    'session_id': 'ses-1',
    'self': {
      'user_id': 'me',
      'idx': 0,
      'role': role,
      'caps': ['subscribe', 'chat:send', 'chat:moderate'],
    },
    'room': {
      'id': 'r',
      'status': 'live',
      'policy': <String, dynamic>{},
      'started_at': 1700000000000,
    },
    'server_time': 1,
    'resumed': false,
    'snapshot': {
      'rev': rev,
      'participants': [
        {
          'user_id': 'me',
          'idx': 0,
          'name': 'me',
          'role': role,
          'media': {'cam': false, 'mic': false},
          'tracks': <String>[],
          'joined_at': 1,
        },
      ],
      'state': <String, dynamic>{},
      'tracks': <dynamic>[],
      'invites': <dynamic>[],
      'chat_tail': <dynamic>[],
    },
  };
}

/// Media engine that records calls and does nothing.
final class FakeMedia implements MediaEngine {
  FakeMedia({this.dataChannels = false});

  int started = 0;
  int disposed = 0;

  /// Whether DataChannels open (else publishData / subscribeData throw,
  /// as when a channel can't be set up).
  final bool dataChannels;

  /// Topic → messages sent over its DataChannel.
  final dataSent = <String, List<Uint8List>>{};

  /// Topic → the receiving channel's callback (to play server batches).
  final dataIn = <String, void Function(Uint8List)>{};

  @override
  Future<DataChannelOut> publishData(String topic) async {
    if (!dataChannels) throw StateError('no data channels');
    return FakeDataOut((m) => (dataSent[topic] ??= []).add(m));
  }

  @override
  Future<DataChannelIn> subscribeData(
    String topic,
    void Function(Uint8List message) onMessage,
  ) async {
    if (!dataChannels) throw StateError('no data channels');
    dataIn[topic] = onMessage;
    return FakeDataIn(() => dataIn.remove(topic));
  }

  @override
  Future<void> start(Map<String, dynamic> caps) async => started++;

  @override
  Future<void> dispose() async => disposed++;

  @override
  Future<String> publish(
    MediaStreamTrack track,
    MediaStream stream, {
    required String source,
    bool paused = false,
    bool simulcast = false,
    bool? landscape,
  }) async {
    publishedLandscape.add(landscape);
    published.add((source: source, paused: paused, simulcast: simulcast));
    return 'track';
  }

  /// The orientation given with each publish.
  final publishedLandscape = <bool?>[];

  /// Every replaced track, in order.
  final replaced = <({MediaStreamTrack track, bool paused})>[];

  @override
  Future<void> replaceTrack(
    String trackId,
    MediaStreamTrack track, {
    required bool paused,
  }) async => replaced.add((track: track, paused: paused));

  /// Every publish, in order.
  final published = <({String source, bool paused, bool simulcast})>[];

  /// Local pause state by track id (last call wins).
  final pausedLocally = <String, bool>{};

  /// Last max send layer by track id.
  final maxSendLayer = <String, int>{};

  /// Like the real engine: ignored for a producer it doesn't have yet.
  @override
  Future<void> setMaxSendLayer(String trackId, int maxLayer) async {
    if (published.isNotEmpty) maxSendLayer[trackId] = maxLayer;
  }

  @override
  Future<void> setPaused(String trackId, {required bool paused}) async =>
      pausedLocally[trackId] = paused;

  final unpublished = <String>[];

  @override
  Future<void> unpublish(String trackId) async => unpublished.add(trackId);

  @override
  Future<RemoteMedia> subscribe(String trackId) async {
    final stream = FakeStream(FakeTrack('media-$trackId'));
    return RemoteMedia(
      trackId: trackId,
      consumerId: 'cons-$trackId',
      stream: stream,
      track: stream.track,
    );
  }

  @override
  Future<void> unsubscribe(RemoteMedia media) async {}

  @override
  Future<InboundVideo> inboundVideo(RemoteMedia media) async =>
      const InboundVideo(frames: 0);

  @override
  Future<List<OutboundLayer>> outboundLayers(String trackId) async => const [];

  @override
  Future<Map<String, Object?>> statsReport() async => {
    'transports': [
      {
        'transport_id': 'recv',
        'rtt_ms': 30.0,
        'bytes_sent': 1,
        'bytes_received': 2,
      },
    ],
    'tracks': <Object>[],
  };
}

/// Connect a [LiveRoom] to [server].
Future<LiveRoom> connectTo(
  FakeServer server, {
  List<FakeMedia>? engines,
  Future<String> Function()? tokenProvider,
  CaptureService? capture,
  RoomOptions options = const RoomOptions(),
  bool dataChannels = false,
}) => LiveRoom.connect(
  url: Uri.parse('ws://test'),
  tokenProvider: tokenProvider ?? () async => 'not.a.jwt',
  connector: server.connect,
  mediaEngine: (SignalClient _) {
    final e = FakeMedia(dataChannels: dataChannels);
    engines?.add(e);
    return e;
  },
  reconnectGrace: const Duration(seconds: 5),
  pingInterval: const Duration(seconds: 30),
  capture: capture,
  options: options,
);

/// Poll until [condition] holds (5 s max).
Future<void> until(bool Function() condition) async {
  final deadline = DateTime.now().add(const Duration(seconds: 5));
  while (!condition()) {
    if (DateTime.now().isAfter(deadline)) {
      throw TimeoutException('condition not met in time');
    }
    await Future<void>.delayed(const Duration(milliseconds: 20));
  }
}

final class FakeDataOut implements DataChannelOut {
  FakeDataOut(this._send);

  final void Function(Uint8List) _send;
  bool _open = true;

  @override
  bool get isOpen => _open;

  @override
  void send(Uint8List message) => _send(message);

  @override
  Future<void> close() async => _open = false;
}

final class FakeDataIn implements DataChannelIn {
  FakeDataIn(this._close);

  final void Function() _close;

  @override
  Future<void> close() async => _close();
}
