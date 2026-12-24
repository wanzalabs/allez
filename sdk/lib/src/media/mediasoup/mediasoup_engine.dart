import 'dart:async';
import 'dart:typed_data';

import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/media/frame_hold.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/media/mediasoup/stats_report.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/util/ids.dart';
import 'package:allez/src/util/logger.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';
// The ONLY file that imports the third-party mediasoup client.
import 'package:mediasfu_mediasoup_client/mediasfu_mediasoup_client.dart' as ms;
// Not exported by the library; needed to pass ICE servers.
// ignore: implementation_imports
import 'package:mediasfu_mediasoup_client/src/handlers/handler_interface.dart'
    show RTCIceCredentialType, RTCIceServer, RTCIceTransportPolicy;

part 'mediasoup_data.dart';
part 'mediasoup_transport.dart';

/// [MediaEngine] on top of mediasoup-client semantics: one send and one recv
/// transport, created lazily, negotiated through [SignalClient].
final class MediasoupEngine implements MediaEngine {
  /// Creates the engine.
  MediasoupEngine(this._signal, {bool forceRelay = false})
    : _forceRelay = forceRelay;

  final SignalClient _signal;

  /// Relay-only ICE: every path through TURN.
  final bool _forceRelay;
  final _device = ms.Device();

  /// RTCP CNAME set on every producer, so all of a client's tracks share
  /// one (receivers group by CNAME for lip sync). Needed anyway for
  /// simulcast: its SDP carries no `a=ssrc` lines, so the client library
  /// sends the CNAME empty, which mediasoup rejects.
  final String _cname = randomId();
  ms.Transport? _send;
  ms.Transport? _recv;
  Future<ms.Transport>? _sendCreating;
  Future<ms.Transport>? _recvCreating;
  final _producerWaiters = <Completer<ms.Producer>>[];
  final _consumerWaiters = <String, Completer<ms.Consumer>>{};
  final _producers = <String, ms.Producer>{};
  final _consumers = <String, ms.Consumer>{};
  final _holds = <String, FrameHold>{};

  /// Milliseconds from the NTP epoch (1900) to the Unix epoch (1970).
  static const _ntpToUnixMs = 2208988800000;

  final _dataProducerWaiters = <String, Completer<ms.DataProducer>>{};
  final _dataConsumerWaiters = <String, Completer<ms.DataConsumer>>{};

  @override
  Future<void> start(Map<String, dynamic> routerCapabilities) async {
    await _device.load(
      routerRtpCapabilities: ms.RtpCapabilities.fromMap(routerCapabilities),
    );
    await _signal.request<wire.Empty>(wire.MessageTypes.mediaDevice, {
      'rtp_capabilities': _capabilitiesToMap(_device.rtpCapabilities),
      'sctp_capabilities': _device.sctpCapabilities.toMap(),
    });
  }

  Future<ms.Transport> _transport(String direction) async {
    final reply = await _signal.request<wire.TransportCreateResult>(
      wire.MessageTypes.transportCreate,
      {
        'direction': direction,
        'sctp': true,
      },
    );
    final transport = _newTransport(direction, reply);

    transport.on('connect', (Map<dynamic, dynamic> d) async {
      final callback = d['callback'] as Function;
      final errback = d['errback'] as Function;
      try {
        final dtls = (d['dtlsParameters'] as ms.DtlsParameters).toMap();
        await _signal.request<wire.Empty>(wire.MessageTypes.transportConnect, {
          'transport_id': transport.id,
          'dtls_parameters': dtls,
        });
        Function.apply(callback, const []);
      } on Object catch (e) {
        Function.apply(errback, [e]);
      }
    });

    if (direction == 'send') {
      _listenProduceData(transport);
      transport.on('produce', (Map<dynamic, dynamic> d) async {
        final callback = d['callback'] as Function;
        final errback = d['errback'] as Function;
        try {
          final kind = d['kind'] as String;
          final rtp = (d['rtpParameters'] as ms.RtpParameters).toMap();
          final rtcp = (rtp['rtcp'] as Map?)?.cast<String, dynamic>() ?? {};
          rtp['rtcp'] = {...rtcp, 'cname': _cname};
          final appData = (d['appData'] as Map?) ?? const {};
          final reply = await _signal.request<wire.TrackRef>(
            wire.MessageTypes.mediaProduce,
            {
              'transport_id': transport.id,
              'kind': kind,
              'source':
                  appData['source'] ??
                  (kind == 'audio' ? 'microphone' : 'camera'),
              'rtp_parameters': rtp,
              if (appData['paused'] == true) 'paused': true,
              if (appData['layers'] case final List<Object?> layers)
                'layers': layers,
              if (appData['orientation'] case final String orientation)
                'orientation': orientation,
            },
          );
          Function.apply(callback, [reply.trackId]);
        } on Object catch (e) {
          Function.apply(errback, [e]);
        }
      });
    }
    transport.on(
      'connectionstatechange',
      (Object? state) => Log.d('$direction transport: $state'),
    );
    await _untilReady(transport);
    return transport;
  }

  Future<ms.Transport> _sendTransport() => _send != null
      ? Future.value(_send)
      : (_sendCreating ??= _transport('send').then((t) => _send = t));

  Future<ms.Transport> _recvTransport() => _recv != null
      ? Future.value(_recv)
      : (_recvCreating ??= _transport('recv').then((t) => _recv = t));

  void _onProducer(ms.Producer producer) {
    if (_producerWaiters.isNotEmpty) {
      _producerWaiters.removeAt(0).complete(producer);
    }
  }

  void _onConsumer(ms.Consumer consumer, [Object? accept]) {
    _consumerWaiters.remove(consumer.id)?.complete(consumer);
  }

  @override
  Future<String> publish(
    MediaStreamTrack track,
    MediaStream stream, {
    required String source,
    bool paused = false,
    bool simulcast = false,
    bool? landscape,
  }) async {
    final transport = await _sendTransport();
    // The Dart client has no "produce paused" option: a disabled track
    // makes the producer start paused.
    if (paused) track.enabled = false;
    final layers = simulcast && source == 'camera'
        ? _cameraLayers()
        : const <ms.RtpEncodingParameters>[];
    final waiter = Completer<ms.Producer>();
    _producerWaiters.add(waiter);
    transport.produce(
      track: track,
      stream: stream,
      source: source,
      appData: {
        'source': source,
        'paused': paused,
        if (layers.isNotEmpty) 'layers': ?_layerSizes(track, layers),
        if (landscape != null)
          'orientation': landscape ? 'landscape' : 'portrait',
      },
      encodings: layers,
      stopTracks: false,
    );
    final producer = await waiter.future.timeout(
      const Duration(seconds: 15),
      onTimeout: () =>
          throw MediaNegotiationException('publishing $source timed out'),
    );
    _producers[producer.id] = producer;
    return producer.id;
  }

  @override
  Future<void> setMaxSendLayer(String trackId, int maxLayer) async {
    // Not Producer.setMaxSpatialLayer: in mediasfu_mediasoup_client 0.1.7
    // it throws on every call (it reassigns a `late final` field). This is
    // what it does underneath: switch encodings on and off in place.
    final sender = _producers[trackId]?.rtpSender;
    final parameters = sender?.parameters;
    final encodings = parameters?.encodings;
    if (sender == null || encodings == null || encodings.length < 2) return;
    for (var i = 0; i < encodings.length; i++) {
      encodings[i].active = i <= maxLayer;
    }
    await sender.setParameters(parameters!);
  }

  /// The tracks that took the place of a producer's own, by track id.
  final _replaced = <String, MediaStreamTrack>{};

  @override
  Future<void> replaceTrack(
    String trackId,
    MediaStreamTrack track, {
    required bool paused,
  }) async {
    // Not Producer.replaceTrack: in mediasfu_mediasoup_client 0.1.7 it
    // only reaches the sender while paused, and keeps the old track.
    final sender = _producers[trackId]?.rtpSender;
    if (sender == null) return;
    track.enabled = !paused;
    _replaced[trackId] = track;
    await sender.replaceTrack(track);
  }

  @override
  Future<void> setPaused(String trackId, {required bool paused}) async {
    final producer = _producers[trackId];
    if (producer == null) return;
    // The producer only knows the track it was made with.
    _replaced[trackId]?.enabled = !paused;
    if (paused) {
      producer.pause();
    } else {
      producer.resume();
    }
  }

  @override
  Future<void> unpublish(String trackId) async {
    _replaced.remove(trackId);
    _producers.remove(trackId)?.close();
  }

  @override
  Future<RemoteMedia> subscribe(String trackId) async {
    final transport = await _recvTransport();
    final reply = await _signal.request<wire.MediaSubscribeResult>(
      wire.MessageTypes.mediaSubscribe,
      {
        'track_id': trackId,
        'transport_id': transport.id,
      },
    );
    final waiter = Completer<ms.Consumer>();
    _consumerWaiters[reply.consumerId] = waiter;
    transport.consume(
      id: reply.consumerId,
      producerId: trackId,
      peerId: trackId,
      kind: reply.kind == wire.MediaKindAV.audio
          ? RTCRtpMediaType.RTCRtpMediaTypeAudio
          : RTCRtpMediaType.RTCRtpMediaTypeVideo,
      rtpParameters: ms.RtpParameters.fromMap(
        _normalizeRtpParameters(reply.rtpParameters),
      ),
    );
    final consumer = await waiter.future.timeout(
      const Duration(seconds: 15),
      onTimeout: () =>
          throw MediaNegotiationException('subscribing to $trackId timed out'),
    );
    _consumers[consumer.id] = consumer;
    await _signal.request<wire.Empty>(wire.MessageTypes.mediaConsumerResume, {
      'consumer_id': consumer.id,
    });
    return RemoteMedia(
      trackId: trackId,
      consumerId: consumer.id,
      stream: consumer.stream,
      track: consumer.track,
    );
  }

  @override
  Future<void> unsubscribe(RemoteMedia media) async {
    _holds.remove(media.consumerId);
    await _consumers.remove(media.consumerId)?.close();
    if (!_signal.isClosed) {
      await _signal.request<wire.Empty>(wire.MessageTypes.mediaUnsubscribe, {
        'consumer_id': media.consumerId,
      });
    }
  }

  @override
  Future<InboundVideo> inboundVideo(RemoteMedia media) async {
    final receiver = _consumers[media.consumerId]?.rtpReceiver;
    if (receiver == null) return const InboundVideo(frames: 0);
    final reports = await receiver.getStats();
    var rttMs = 0.0;
    for (final r in reports) {
      if (r.type == 'candidate-pair' && r.values['nominated'] == true) {
        final rtt = r.values['currentRoundTripTime'] as num?;
        rttMs = (rtt?.toDouble() ?? 0) * 1000;
      }
    }
    for (final r in reports) {
      if (r.type != 'inbound-rtp') continue;
      final v = r.values;
      final held = _holds
          .putIfAbsent(media.consumerId, FrameHold.new)
          .read(
            v['jitterBufferDelay'] as num?,
            v['jitterBufferEmittedCount'] as num?,
          );
      return InboundVideo(
        behindMs: held == null ? null : (held + rttMs / 2).round(),
        frames: (v['framesDecoded'] as num?)?.toInt() ?? 0,
        width: (v['frameWidth'] as num?)?.toInt(),
        height: (v['frameHeight'] as num?)?.toInt(),
        bytes: (v['bytesReceived'] as num?)?.toInt() ?? 0,
        playoutCaptureMs: switch (v['estimatedPlayoutTimestamp']) {
          // NTP ms (since 1900) -> Unix ms.
          final num ntp when ntp > _ntpToUnixMs => ntp.toInt() - _ntpToUnixMs,
          _ => null,
        },
      );
    }
    return const InboundVideo(frames: 0);
  }

  final _stats = StatsBuilder();

  @override
  Future<Map<String, Object?>> statsReport() async {
    final now = DateTime.now().millisecondsSinceEpoch;
    final transports = <Map<String, Object?>>[];
    for (final t in [_send, _recv].nonNulls) {
      try {
        if (_stats.transport(t.id, await t.getState()) case final s?) {
          transports.add(s);
        }
      } on Object catch (_) {
        // Closing; skip it this round.
      }
    }
    final tracks = <Map<String, Object?>>[];
    for (final c in _consumers.values) {
      final receiver = c.rtpReceiver;
      if (receiver == null) continue;
      final s = _stats.inbound(c.producerId, await receiver.getStats(), now);
      if (s != null) tracks.add(s);
    }
    for (final MapEntry(key: trackId, value: p) in _producers.entries) {
      final sender = p.rtpSender;
      if (sender == null) continue;
      final s = _stats.outbound(trackId, await sender.getStats(), now);
      if (s != null) tracks.add(s);
    }
    return {'transports': transports, 'tracks': tracks};
  }

  @override
  Future<List<OutboundLayer>> outboundLayers(String trackId) async {
    final sender = _producers[trackId]?.rtpSender;
    if (sender == null) return const [];
    return [
      for (final r in await sender.getStats())
        if (r.type == 'outbound-rtp')
          OutboundLayer(
            rid: r.values['rid'] as String? ?? '',
            bytesSent: (r.values['bytesSent'] as num?)?.toInt() ?? 0,
            width: (r.values['frameWidth'] as num?)?.toInt(),
            height: (r.values['frameHeight'] as num?)?.toInt(),
            fps: (r.values['framesPerSecond'] as num?)?.toDouble(),
          ),
    ]..sort((a, b) => a.rid.compareTo(b.rid));
  }

  @override
  Future<DataChannelOut> publishData(String topic) => _publishData(topic);

  @override
  Future<DataChannelIn> subscribeData(
    String topic,
    void Function(Uint8List message) onMessage,
  ) => _subscribeData(topic, onMessage);

  @override
  Future<void> dispose() async {
    for (final c in _consumers.values) {
      await c.close();
    }
    for (final p in _producers.values) {
      p.close();
    }
    _consumers.clear();
    _holds.clear();
    _producers.clear();
    _replaced.clear();
    await _send?.close();
    await _recv?.close();
  }
}

/// Full device capabilities for the server. The client library's own
/// `RtpCapabilities.toMap()` omits `headerExtensions`, which the SFU needs
/// (transport-cc, abs-send-time drive bandwidth estimation).
Map<String, dynamic> _capabilitiesToMap(ms.RtpCapabilities caps) => {
  'codecs': [for (final c in caps.codecs) c.toMap()],
  'headerExtensions': [
    for (final h in caps.headerExtensions)
      {
        if (h.kind != null) 'kind': ms.RTCRtpMediaTypeExtension.value(h.kind!),
        'uri': h.uri,
        'preferredId': h.preferredId,
        'preferredEncrypt': h.preferredEncrypt ?? false,
        'direction': (h.direction ?? ms.RtpHeaderDirection.SendRecv).value,
      },
  ],
};

/// The client library starts each transport's peer connection without
/// awaiting it, so using a transport immediately can hit a null peer
/// connection. `getState()` (transport stats) throws until the peer
/// connection exists; poll it
/// (bounded) before the transport is used.
Future<void> _untilReady(ms.Transport transport) async {
  final deadline = DateTime.now().add(const Duration(seconds: 5));
  while (true) {
    try {
      await transport.getState();
      return;
    } on Object {
      if (DateTime.now().isAfter(deadline)) {
        throw const MediaNegotiationException('transport did not start');
      }
      await Future<void>.delayed(const Duration(milliseconds: 20));
    }
  }
}

/// The server omits empty optional members (`parameters: {}`,
/// `rtcpFeedback: []`, `rtcp: {}`); the client library's parsers require
/// them. Fill the defaults in before parsing.
Map<String, dynamic> _normalizeRtpParameters(Map<String, dynamic> rtp) {
  Map<String, dynamic> withDefaults(
    Object? item,
    Map<String, Object> defaults,
  ) => {...defaults, ...((item as Map?)?.cast<String, dynamic>() ?? {})};
  return {
    ...rtp,
    'codecs': [
      for (final c in (rtp['codecs'] as List?) ?? const [])
        withDefaults(c, {'parameters': {}, 'rtcpFeedback': []}),
    ],
    'headerExtensions': [
      for (final h in (rtp['headerExtensions'] as List?) ?? const [])
        withDefaults(h, {'parameters': {}, 'encrypt': false}),
    ],
    'encodings': (rtp['encodings'] as List?) ?? const [],
    'rtcp': withDefaults(rtp['rtcp'], {'reducedSize': true}),
  };
}

/// Camera simulcast layers. `scalabilityMode` must be set:
/// the Dart mediasoup client crashes on encodings without one.
List<ms.RtpEncodingParameters> _cameraLayers() => [
  for (final (scale, bitrate, fps) in const [
    (4.0, 150000, 15),
    (2.0, 500000, 30),
    (1.0, 2000000, 30),
  ])
    ms.RtpEncodingParameters(
      scalabilityMode: 'L1T3',
      scaleResolutionDownBy: scale,
      maxBitrate: bitrate,
      maxFramerate: fps,
    ),
];

/// Each simulcast layer's encoded size, from the capture size and the
/// layers' scale factors (sent with the produce so the server can match
/// layers to tile sizes). Null if the capture size is unknown.
List<Map<String, Object>>? _layerSizes(
  MediaStreamTrack track,
  List<ms.RtpEncodingParameters> layers,
) {
  final settings = track.getSettings();
  final (w, h) = (settings['width'], settings['height']);
  if (w is! num || h is! num || w <= 0 || h <= 0) return null;
  return [
    for (final (i, l) in layers.indexed)
      {
        'id': 'r$i',
        'width': (w / (l.scaleResolutionDownBy ?? 1)).floor(),
        'height': (h / (l.scaleResolutionDownBy ?? 1)).floor(),
      },
  ];
}
