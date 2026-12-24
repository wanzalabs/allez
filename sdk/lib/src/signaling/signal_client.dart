import 'dart:async';
import 'dart:convert';

import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/protocol/generated/protocol.dart';
import 'package:allez/src/signaling/signal_transport.dart';
import 'package:allez/src/util/logger.dart';

/// A decoded server → client message (event or command).
final class ServerMessage {
  /// Creates a message.
  const ServerMessage(this.type, this.payload, {this.id});

  /// Message type `t`.
  final String type;

  /// Decoded payload (a generated protocol class).
  final Object payload;

  /// Present on commands, which the client must answer.
  final String? id;
}

/// Request/reply over a [SignalTransport]: assigns ids, correlates replies,
/// enforces timeouts, maps errors to [AllezException]s, and decodes server
/// events with the generated decoders.
final class SignalClient {
  /// Wraps an open transport.
  SignalClient(
    this._transport, {
    Duration requestTimeout = const Duration(seconds: 10),
  }) : _timeout = requestTimeout {
    _sub = _transport.incoming.listen(
      _onFrame,
      onDone: _onDone,
      onError: (Object e) => _onDone(),
    );
  }

  final SignalTransport _transport;
  final Duration _timeout;
  late final StreamSubscription<String> _sub;
  final _pending = <String, ({String type, Completer<Object> completer})>{};
  final _messages = StreamController<ServerMessage>.broadcast();
  final _closed = Completer<int?>();
  var _nextId = 0;

  /// Server events and commands.
  Stream<ServerMessage> get messages => _messages.stream;

  /// Completes with the close code when the connection ends.
  Future<int?> get closed => _closed.future;

  /// Whether the connection has ended.
  bool get isClosed => _closed.isCompleted;

  /// Send a request and wait for its typed result.
  Future<T> request<T extends Object>(
    String type,
    Map<String, dynamic> payload,
  ) {
    if (isClosed) return Future.error(const NotConnectedException());
    final id = 'c-${++_nextId}';
    final completer = Completer<Object>();
    _pending[id] = (type: type, completer: completer);
    _send(type, payload, id: id);
    return completer.future
        .timeout(
          _timeout,
          onTimeout: () {
            _pending.remove(id);
            throw RequestTimeoutException('$type timed out after $_timeout');
          },
        )
        .then((v) => v as T);
  }

  /// Send an event (no reply expected).
  void notify(String type, Map<String, dynamic> payload) =>
      _send(type, payload);

  /// Answer a server command (a [ServerMessage] with an `id`).
  void answer(String commandId, {Map<String, dynamic> payload = const {}}) {
    if (!isClosed) _send('ok', payload, re: commandId);
  }

  void _send(
    String type,
    Map<String, dynamic> payload, {
    String? id,
    String? re,
  }) {
    final env = Envelope(
      v: 0,
      t: type,
      id: id,
      re: re,
      ts: DateTime.now().millisecondsSinceEpoch,
      d: payload,
    );
    final text = jsonEncode(env.toJson());
    Log.d('→ ${redact(text)}');
    _transport.send(text);
  }

  void _onFrame(String text) {
    Log.d('← ${redact(text)}');
    final Envelope env;
    try {
      env = Envelope.fromJson(
        (jsonDecode(text) as Map).cast<String, dynamic>(),
      );
    } on Object catch (e) {
      Log.w('dropping malformed frame', e);
      return;
    }
    final re = env.re;
    if (re != null) return _onReply(re, env);
    final decoder = serverMessageDecoders[env.t];
    if (decoder == null) {
      Log.d('ignoring unknown message type ${env.t}');
      return;
    }
    try {
      _messages.add(ServerMessage(env.t, decoder(env.d), id: env.id));
    } on Object catch (e) {
      Log.w('dropping undecodable ${env.t}', e);
    }
  }

  void _onReply(String re, Envelope env) {
    final pending = _pending.remove(re);
    if (pending == null) return;
    try {
      if (env.t == 'error') {
        final err = ErrorPayload.fromJson(env.d);
        pending.completer.completeError(
          ServerException(err.code, err.message, reason: err.reason),
        );
        return;
      }
      final decoder = resultDecoders[pending.type];
      pending.completer.complete(decoder == null ? env.d : decoder(env.d));
    } on Object catch (e) {
      pending.completer.completeError(
        MediaNegotiationException('bad reply to ${pending.type}: $e'),
      );
    }
  }

  void _onDone() {
    if (_closed.isCompleted) return;
    final code = _transport.closeCode;
    for (final p in _pending.values) {
      p.completer.completeError(
        ConnectionException('connection closed', closeCode: code),
      );
    }
    _pending.clear();
    _closed.complete(code);
    unawaited(_messages.close());
  }

  /// Close the connection.
  Future<void> close() async {
    await _transport.close();
    await _sub.cancel();
    _onDone();
  }
}

/// [frame] with TURN credentials and tokens blanked, for debug logs.
String redact(String frame) => frame.replaceAllMapped(
  RegExp('"(credential|token)":"[^"]*"'),
  (m) => '"${m[1]}":"…"',
);
