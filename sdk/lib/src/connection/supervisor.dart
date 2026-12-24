import 'dart:async';
import 'dart:io' show Platform;
import 'dart:math';

import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/connection/server_clock.dart';
import 'package:allez/src/connection/token_expiry.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/signaling/signal_transport.dart';
import 'package:allez/src/util/logger.dart';

/// SDK version sent to the server.
const allezSdkVersion = '0.1.0';

/// Close codes after which the SDK must not reconnect.
const fatalCloseCodes = {4001, 4003, 4009, 4010, 4400};

/// What the supervisor reports to its owner (the room).
abstract interface class SupervisorListener {
  /// Joined (first time or after a reconnect). Media must be set up again
  /// on [signal] when [reconnect] is true.
  Future<void> onJoined(
    wire.RoomJoinResult result,
    SignalClient signal, {
    required bool reconnect,
  });

  /// A server event or command.
  void onMessage(ServerMessage message);

  /// The connection dropped; reconnecting.
  void onReconnecting();

  /// Gave up, or the server closed for good.
  void onClosed(String reason);

  /// The last room revision applied (sent when resuming).
  int get revision;
}

/// Keeps one room connection alive: join, keepalive pings, reconnect with
/// backoff + resume, and token renewal.
final class ConnectionSupervisor {
  /// Creates a supervisor; call [start].
  ConnectionSupervisor({
    required this.url,
    required this.tokenProvider,
    required this.connector,
    required this.deviceId,
    required this.listener,
    this.requestTimeout = const Duration(seconds: 10),
    this.grace = const Duration(seconds: 30),
    this.pingInterval = const Duration(seconds: 5),
    this.pingTimeout = const Duration(seconds: 5),
    Random? random,
  }) : _random = random ?? Random();

  /// Server WebSocket URL.
  final Uri url;

  /// Fresh token from the app's backend.
  final Future<String> Function() tokenProvider;

  /// Opens transports.
  final SignalConnector connector;

  /// Stable per-room-object device id.
  final String deviceId;

  /// Owner callbacks.
  final SupervisorListener listener;

  /// Per-request timeout.
  final Duration requestTimeout;

  /// How long to keep trying to reconnect (the server's grace period).
  final Duration grace;

  /// Keepalive interval.
  final Duration pingInterval;

  /// A ping without a pong for this long means the connection is dead.
  final Duration pingTimeout;

  final Random _random;

  /// The server's clock, from the pings (kept across reconnects).
  final clock = ServerClock();
  SignalClient? _signal;
  String? _sessionId;
  Timer? _pingTimer;
  Timer? _renewTimer;
  var _stopped = false;
  var _reconnecting = false;

  /// The current connection, if any.
  SignalClient? get signal => _signal;

  /// First connect + join. Throws on failure (no retry).
  Future<void> start() => _connectAndJoin(reconnect: false);

  /// Leave and stop everything (no reconnect).
  Future<void> stop() async {
    _stopped = true;
    _pingTimer?.cancel();
    _renewTimer?.cancel();
    final signal = _signal;
    if (signal != null && !signal.isClosed) {
      try {
        await signal
            .request<wire.Empty>(wire.MessageTypes.roomLeave, {})
            .timeout(const Duration(seconds: 2));
      } on Object {
        // Leaving is best effort; the server times us out otherwise.
      }
      await signal.close();
    }
  }

  /// The server ended our membership (kicked, room ended): stop for good
  /// without leaving and without reconnecting. The close that follows is
  /// ignored. The socket stays open a moment so replies already on their
  /// way (e.g. to our own `room.end`) still arrive; the server closes it
  /// anyway.
  void halt() {
    _stopped = true;
    _pingTimer?.cancel();
    _renewTimer?.cancel();
    final signal = _signal;
    if (signal != null) {
      unawaited(
        Future<void>.delayed(const Duration(seconds: 1), signal.close),
      );
    }
  }

  Future<void> _connectAndJoin({required bool reconnect}) async {
    final transport = await connector(url);
    final signal = SignalClient(transport, requestTimeout: requestTimeout);
    try {
      final token = await tokenProvider();
      final sessionId = _sessionId;
      final result = await signal.request<wire.RoomJoinResult>(
        wire.MessageTypes.roomJoin,
        {
          'token': token,
          'device_id': deviceId,
          'client': {
            'sdk': 'flutter',
            'sdk_version': allezSdkVersion,
            'platform': Platform.isIOS ? 'ios' : 'android',
          },
          if (reconnect && sessionId != null)
            'resume': {'session_id': sessionId, 'rev': listener.revision},
        },
      );
      _sessionId = result.sessionId;
      _signal = signal;
      signal.messages.listen(_onMessage);
      unawaited(signal.closed.then((code) => _onClosed(signal, code)));
      _startPings(signal);
      _scheduleRenewal(token);
      Log.i(
        '${reconnect ? 'rejoined' : 'joined'} ${result.room.id}'
        '${result.resumed ? ' (resumed)' : ''}',
      );
      await listener.onJoined(result, signal, reconnect: reconnect);
    } on Object {
      await signal.close();
      rethrow;
    }
  }

  void _onMessage(ServerMessage message) {
    if (message.type == wire.MessageTypes.authExpiring) {
      unawaited(_renew());
      return;
    }
    listener.onMessage(message);
  }

  void _startPings(SignalClient signal) {
    _pingTimer?.cancel();
    // One at once, so the clock is estimated before the first data sample.
    unawaited(_ping(signal));
    _pingTimer = Timer.periodic(pingInterval, (_) => _ping(signal));
  }

  Future<void> _ping(SignalClient signal) async {
    if (signal.isClosed) return;
    try {
      final t0 = DateTime.now().millisecondsSinceEpoch;
      final pong = await signal
          .request<wire.PongResult>(wire.MessageTypes.ping, {'t0': t0})
          .timeout(pingTimeout);
      clock.add(
        t0: t0,
        t1: pong.t1,
        t2: pong.t2,
        t3: DateTime.now().millisecondsSinceEpoch,
      );
    } on Object {
      Log.w('keepalive failed; treating the connection as lost');
      await signal.close();
    }
  }

  void _scheduleRenewal(String token) {
    _renewTimer?.cancel();
    final exp = tokenExpiry(token);
    if (exp == null) return;
    var wait = exp.difference(DateTime.now()) - const Duration(seconds: 60);
    if (wait.isNegative) wait = Duration.zero;
    _renewTimer = Timer(wait, () => unawaited(_renew()));
  }

  Future<void> _renew() async {
    final signal = _signal;
    if (_stopped || signal == null || signal.isClosed) return;
    try {
      final token = await tokenProvider();
      await signal.request<wire.AuthRenewResult>(wire.MessageTypes.authRenew, {
        'token': token,
      });
      _scheduleRenewal(token);
      Log.d('token renewed');
    } on Object catch (e) {
      Log.w('token renewal failed; retrying', e);
      _renewTimer?.cancel();
      _renewTimer = Timer(
        const Duration(seconds: 5),
        () => unawaited(_renew()),
      );
    }
  }

  void _onClosed(SignalClient signal, int? code) {
    if (!identical(signal, _signal)) return; // an old connection
    _pingTimer?.cancel();
    _renewTimer?.cancel();
    if (_stopped) return;
    if (code != null && fatalCloseCodes.contains(code)) {
      listener.onClosed('closed by server ($code)');
      return;
    }
    unawaited(_reconnect());
  }

  Future<void> _reconnect() async {
    if (_reconnecting) return;
    _reconnecting = true;
    listener.onReconnecting();
    final deadline = DateTime.now().add(grace);
    var attempt = 0;
    try {
      while (!_stopped && DateTime.now().isBefore(deadline)) {
        await Future<void>.delayed(_backoff(attempt++));
        if (_stopped) return;
        try {
          await _connectAndJoin(reconnect: true);
          return;
        } on ServerException catch (e) {
          if (e.code == wire.ErrorCode.unauthorized ||
              e.code == wire.ErrorCode.forbidden ||
              e.code == wire.ErrorCode.roomClosed) {
            listener.onClosed('reconnect refused: ${e.message}');
            return;
          }
          Log.w('reconnect attempt $attempt failed', e);
        } on Object catch (e) {
          Log.w('reconnect attempt $attempt failed', e);
        }
      }
      if (!_stopped) listener.onClosed('could not reconnect');
    } finally {
      _reconnecting = false;
    }
  }

  /// 250 ms doubling to 8 s, with 50–100 % jitter.
  Duration _backoff(int attempt) {
    final base = min(8000, 250 * pow(2, attempt).toInt());
    return Duration(
      milliseconds: (base * (0.5 + _random.nextDouble() / 2)).round(),
    );
  }
}
