import 'dart:async';

import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/local_participant.dart';
import 'package:allez/src/api/room_chat.dart';
import 'package:allez/src/api/room_cohost.dart';
import 'package:allez/src/api/room_data.dart';
import 'package:allez/src/api/room_layers.dart';
import 'package:allez/src/api/room_moderation.dart';
import 'package:allez/src/api/room_options.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/api/room_quality.dart';
import 'package:allez/src/api/room_speakers.dart';
import 'package:allez/src/api/shared_state.dart';
import 'package:allez/src/api/stats_reporter.dart';
import 'package:allez/src/connection/server_clock.dart';
import 'package:allez/src/connection/supervisor.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/core/moderation_reducer.dart' show kindFrom;
import 'package:allez/src/core/reducer.dart';
import 'package:allez/src/core/room_event.dart';
import 'package:allez/src/media/capture.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/media/mediasoup/mediasoup_engine.dart';
import 'package:allez/src/platform/background_publishing.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/signaling/signal_transport.dart';
import 'package:allez/src/util/ids.dart';
import 'package:allez/src/util/logger.dart';
import 'package:flutter/foundation.dart';

/// Supplies a fresh access token minted by your backend. Called on every
/// (re)join and before the current token expires.
typedef TokenProvider = Future<String> Function();

/// Builds the media engine for one connection.
typedef MediaEngineFactory = MediaEngine Function(SignalClient signal);

/// A live room: the entry point of the SDK. Reconnects on its own after
/// network drops and renews tokens before they expire.
///
/// ```dart
/// final room = await LiveRoom.connect(url: url, tokenProvider: fetchToken);
/// room.events.listen(...);
/// await room.local.publishCamera();
/// ```
final class LiveRoom implements SupervisorListener {
  LiveRoom._(
    this._options,
    this._mediaFactory,
    CaptureService capture,
    BackgroundPublishing? background,
  ) : _background =
          background ??
          BackgroundPublishing(
            title: _options.background.title,
            text: _options.background.text,
            enabled: _options.background.enabled,
          ) {
    local = LocalParticipant(
      () => _media,
      capture,
      () => _state.value.capabilities,
      () => _supervisor.signal,
      () => _state.value.tracks,
      simulcast: _options.simulcast,
    );
    local.publishedSources.addListener(_onPublishedSources);
  }

  /// The foreground service that keeps publishing in the background.
  final BackgroundPublishing _background;

  void _onPublishedSources() {
    final s = local.publishedSources.value;
    unawaited(
      _background.update(
        camera: s.contains('camera'),
        microphone: s.contains('microphone'),
      ),
    );
  }

  final RoomOptions _options;
  final MediaEngineFactory _mediaFactory;
  late final ConnectionSupervisor _supervisor;
  MediaEngine? _media;
  final _state = ValueNotifier<RoomState>(RoomState.initial);
  final _events = StreamController<RoomEvent>.broadcast();
  final _subscriptions = ValueNotifier<Map<String, RemoteMedia>>(const {});
  var _disposed = false;

  /// You.
  late final LocalParticipant local;

  late final _port = _Port(this);

  /// Shared room state (typed keys with revisions).
  late final SharedState shared = SharedState(_port);

  /// Room chat.
  late final RoomChat chat = RoomChat(_port);

  /// Co-hosting: request, invite, answer.
  late final RoomCohost cohost = RoomCohost(_port);

  /// Simulcast: cap the quality you receive per track.
  late final RoomLayers layers = RoomLayers(
    _port,
    (id) => _subscriptions.value[id]?.consumerId,
  );

  /// The server's clock, estimated from keepalive pings: `clock.now()`
  /// minus a data sample's `ts` is its age on any device.
  ServerClock get clock => _supervisor.clock;

  /// Data tracks: publish topics, receive samples.
  late final RoomData data = RoomData(_port);

  /// Your quality level from your connection, and the data saver.
  late final RoomQuality quality = RoomQuality(_port);

  late final _statsReporter = StatsReporter(
    _port,
    () => quality.level.value.index,
    _options.statsInterval,
  );

  /// Who is talking: the dominant speaker and everyone speaking now.
  final RoomSpeakers speakers = RoomSpeakers();

  /// Moderation (needs the `moderate` capability).
  late final RoomModeration moderation = RoomModeration(_port);

  /// Current room state (participants, tracks, connection).
  ValueListenable<RoomState> get state => _state;

  /// Everything that happens, as typed events.
  Stream<RoomEvent> get events => _events.stream;

  /// Remote tracks we receive, by track id, ready to render.
  ValueListenable<Map<String, RemoteMedia>> get subscriptions => _subscriptions;

  /// Connect, join, and prepare media.
  static Future<LiveRoom> connect({
    required Uri url,
    required TokenProvider tokenProvider,
    RoomOptions options = const RoomOptions(),
    @visibleForTesting
    SignalConnector connector = WebSocketSignalTransport.connect,
    @visibleForTesting MediaEngineFactory? mediaEngine,
    @visibleForTesting Duration? reconnectGrace,
    @visibleForTesting Duration? pingInterval,
    @visibleForTesting CaptureService? capture,
    @visibleForTesting BackgroundPublishing? background,
  }) async {
    final room = LiveRoom._(
      options,
      mediaEngine ??
          (signal) => MediasoupEngine(signal, forceRelay: options.forceRelay),
      capture ?? CaptureService(),
      background,
    );
    room._supervisor = ConnectionSupervisor(
      url: url,
      tokenProvider: tokenProvider,
      connector: (u) async {
        try {
          return await connector(u);
        } on Object catch (e) {
          throw ConnectionException('cannot reach $u: $e');
        }
      },
      deviceId: options.deviceId ?? randomId(),
      listener: room,
      requestTimeout: options.requestTimeout,
      grace: reconnectGrace ?? const Duration(seconds: 30),
      pingInterval: pingInterval ?? const Duration(seconds: 5),
    );
    try {
      await room._supervisor.start();
      return room;
    } on Object {
      await room.disconnect();
      rethrow;
    }
  }

  // ---- SupervisorListener ------------------------------------------------

  @override
  int get revision => _state.value.revision;

  @override
  Future<void> onJoined(
    wire.RoomJoinResult result,
    SignalClient signal, {
    required bool reconnect,
  }) async {
    _apply(JoinedAction(result));
    speakers.reset();
    await _resetMedia(signal);
    await quality.onJoined();
    _statsReporter.start();
    unawaited(
      data.onJoined(result.snapshot?.data, result.room.policy.dataTracks),
    );
    // Drop anything we may no longer publish (e.g. demoted while offline),
    // then republish the rest.
    await local.enforce(_state.value.capabilities);
    if (reconnect) await local.republish(_media!);
    if (_options.autoSubscribe) {
      final self = _state.value.selfId;
      for (final t in _state.value.tracks.values) {
        if (t.ownerId != self) unawaited(_autoSubscribe(t.id));
      }
    }
  }

  @override
  void onMessage(ServerMessage message) {
    final payload = message.payload;
    if (payload is wire.MediaStopCommand) {
      unawaited(_onMediaStop(payload, message.id));
      return;
    }
    if (payload is wire.DataBatchEvent) {
      data.onBatch(payload);
      return;
    }
    if (payload is wire.RoomSpeakersEvent) {
      speakers.onEvent(payload);
      return;
    }
    if (payload is wire.ParticipantLeftEvent) data.onLeft(payload.userId);
    if (payload is wire.SubscriptionLevelEvent) {
      final level = quality.onLevel(payload.level);
      if (level != null && !_events.isClosed) _events.add(LevelChanged(level));
      return;
    }
    if (payload is wire.SubscriptionLayerEvent) {
      // Subscription state, not room state: no reducer involved.
      final trackId = _subscriptions.value.entries
          .where((e) => e.value.consumerId == payload.consumerId)
          .map((e) => e.key)
          .firstOrNull;
      if (trackId != null && !_events.isClosed) {
        _events.add(
          SubscriptionLayerChanged(
            trackId,
            layerFrom(payload.layer),
            payload.reason.wire,
          ),
        );
      }
      return;
    }
    final selfBefore = _state.value.capabilities;
    _apply(ServerEventAction(message.type, payload));
    if (!identical(selfBefore, _state.value.capabilities)) {
      unawaited(local.enforce(_state.value.capabilities));
    }
    switch (payload) {
      case wire.MediaSendLayersEvent(:final trackId, :final maxLayer):
        if (layerFrom(maxLayer) case final layer?) {
          unawaited(local.applySendLayers(trackId, layer.index));
        }
      case wire.MediaMutedEvent(:final kind):
        unawaited(local.onMuted(kindFrom(kind)));
      case wire.TrackPublishedEvent() || wire.TrackUpdatedEvent():
        unawaited(local.syncPaused());
      // Terminal on the message itself: a lost close frame must not turn
      // into a silent auto-rejoin.
      case wire.RoomKickedEvent():
        _supervisor.halt();
        onClosed('kicked');
      case wire.RoomEndedEvent():
        _supervisor.halt();
        onClosed('room ended');
    }
  }

  /// The server already closed these producers; stop our capture and
  /// confirm.
  Future<void> _onMediaStop(wire.MediaStopCommand cmd, String? id) async {
    Log.i('server stopped ${cmd.trackIds.length} track(s): ${cmd.reason.wire}');
    await local.stop(cmd.trackIds);
    if (id != null) _supervisor.signal?.answer(id);
  }

  @override
  void onReconnecting() => _apply(const ReconnectingAction());

  @override
  void onClosed(String reason) {
    _statsReporter.stop();
    _apply(DisconnectedAction(reason));
    // Closed for good (kicked, ended, reconnect gave up): release the
    // camera and microphone, and the background service with them.
    unawaited(local.releaseAll());
    unawaited(_background.stop());
    unawaited(_teardown());
  }

  // ---- internals ---------------------------------------------------------

  /// A fresh engine per connection; the old one's transports are dead.
  Future<void> _resetMedia(SignalClient signal) async {
    final old = _media;
    _media = null;
    await _dropAllSubscriptions();
    await old?.dispose();
    final engine = _mediaFactory(signal);
    final caps = await signal.request<wire.MediaCapabilitiesResult>(
      wire.MessageTypes.mediaCapabilities,
      {},
    );
    await engine.start(caps.routerRtpCapabilities);
    _media = engine;
  }

  void _apply(RoomAction action) {
    if (_disposed) return;
    final (:state, :events) = reduce(_state.value, action);
    _state.value = state;
    for (final e in events) {
      _events.add(e);
      switch (e) {
        case TrackPublished(:final track)
            when _options.autoSubscribe && action is ServerEventAction:
          unawaited(_autoSubscribe(track.id));
        case TrackUnpublished(:final track):
          unawaited(_dropSubscription(track.id));
        default:
      }
    }
  }

  Future<void> _autoSubscribe(String trackId) async {
    try {
      await subscribe(trackId);
    } on AllezException catch (e) {
      Log.w('auto-subscribe $trackId failed', e);
    }
  }

  /// Receive a remote track (no-op if already subscribed).
  Future<RemoteMedia> subscribe(String trackId) async {
    final existing = _subscriptions.value[trackId];
    if (existing != null) return existing;
    final engine = _media ?? (throw const NotConnectedException());
    final media = await engine.subscribe(trackId);
    if (!identical(engine, _media)) {
      // A reconnect happened meanwhile; this subscription is already dead.
      throw const NotConnectedException('reconnected during subscribe');
    }
    _subscriptions.value = {..._subscriptions.value, trackId: media};
    unawaited(layers.reapply(trackId));
    return media;
  }

  Future<void> _dropSubscription(String trackId) async {
    final media = _subscriptions.value[trackId];
    if (media == null) return;
    _subscriptions.value = {..._subscriptions.value}..remove(trackId);
    await media.stream.dispose();
  }

  Future<void> _dropAllSubscriptions() async {
    final all = _subscriptions.value.values.toList();
    _subscriptions.value = const {};
    for (final m in all) {
      await m.stream.dispose();
    }
  }

  /// What we receive for a subscribed track: frames decoded, current size
  /// and bytes (diagnostics; for audio only bytes).
  Future<InboundVideo> inboundVideo(String trackId) async {
    final media = _subscriptions.value[trackId];
    final engine = _media;
    return media == null || engine == null
        ? const InboundVideo(frames: 0)
        : engine.inboundVideo(media);
  }

  Future<void> _teardown() async {
    await _dropAllSubscriptions();
    await _media?.dispose();
    _media = null;
  }

  /// Leave the room and release everything.
  Future<void> disconnect() async {
    if (_disposed) return;
    _statsReporter.stop();
    await _supervisor.stop();
    _apply(const DisconnectedAction('left'));
    _disposed = true;
    local.publishedSources.removeListener(_onPublishedSources);
    await _background.stop();
    layers.dispose();
    quality.dispose();
    data.dispose();
    await local.dispose();
    await _teardown();
    await _events.close();
  }
}

/// Connects the sub-APIs to the room without widening `LiveRoom`'s API.
final class _Port implements RoomPort {
  _Port(this._room);

  final LiveRoom _room;

  @override
  SignalClient? get signal {
    final s = _room._supervisor.signal;
    final connected =
        _room._state.value.connection == LiveConnectionState.connected;
    return connected && s != null && !s.isClosed ? s : null;
  }

  @override
  ValueListenable<RoomState> get state => _room._state;

  @override
  MediaEngine? get media => signal == null ? null : _room._media;

  @override
  ServerClock get clock => _room._supervisor.clock;

  @override
  Future<int?> frameCaptureMs(String trackId) async {
    final v = await _room.inboundVideo(trackId);
    if (v.playoutCaptureMs case final exact?) return exact;
    // No sound beside the video, so WebRTC doesn't say.
    final behind = v.behindMs;
    return behind == null ? null : clock.nowMs() - behind;
  }

  @override
  Future<void> untilConnected(Duration timeout) {
    bool ready() => signal != null;
    if (ready()) return Future.value();
    final done = Completer<void>();
    void listener() {
      final c = _room._state.value.connection;
      if (ready() && !done.isCompleted) done.complete();
      if (c == LiveConnectionState.disconnected && !done.isCompleted) {
        done.completeError(const NotConnectedException('room closed'));
      }
    }

    _room._state.addListener(listener);
    return done.future
        .timeout(
          timeout,
          onTimeout: () =>
              throw const NotConnectedException('reconnect timed out'),
        )
        .whenComplete(() => _room._state.removeListener(listener));
  }

  @override
  void applyChatHistory(List<wire.ChatMessage> older) =>
      _room._apply(ChatHistoryAction(older));
}
