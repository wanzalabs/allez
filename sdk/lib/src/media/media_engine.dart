import 'dart:typed_data';

import 'package:flutter_webrtc/flutter_webrtc.dart';

/// A track we receive, ready to render.
final class RemoteMedia {
  /// Creates remote media.
  const RemoteMedia({
    required this.trackId,
    required this.consumerId,
    required this.stream,
    required this.track,
  });

  /// Server track id.
  final String trackId;

  /// Server consumer id.
  final String consumerId;

  /// Stream containing [track] (attach to a renderer).
  final MediaStream stream;

  /// The media track.
  final MediaStreamTrack track;
}

/// What we receive for one track (from WebRTC stats). Frames and size
/// are for video; bytes for both kinds.
final class InboundVideo {
  /// Creates the stats.
  const InboundVideo({
    required this.frames,
    this.width,
    this.height,
    this.bytes = 0,
    this.playoutCaptureMs,
    this.behindMs,
  });

  /// Frames decoded so far.
  final int frames;

  /// Current decoded size, when known.
  final int? width;

  /// Current decoded height, when known.
  final int? height;

  /// Bytes received so far.
  final int bytes;

  /// When the frame now playing was captured, in **server time** (Unix
  /// ms): WebRTC's `estimatedPlayoutTimestamp`, from the clock reports the
  /// SFU writes with the server's clock. Null until
  /// known, and for a publisher who sends no sound.
  final int? playoutCaptureMs;

  /// About how long ago the frame now playing left the server, in ms: how
  /// long frames are held before they play, plus half the round trip.
  /// Null before the first frame.
  final int? behindMs;
}

/// What we send for one simulcast layer of a published track.
final class OutboundLayer {
  /// Creates the stats.
  const OutboundLayer({
    required this.rid,
    required this.bytesSent,
    this.width,
    this.height,
    this.fps,
  });

  /// Layer id (`r0`..`r2`; empty for a single stream).
  final String rid;

  /// Bytes sent so far.
  final int bytesSent;

  /// Encoded width, when known.
  final int? width;

  /// Encoded height, when known.
  final int? height;

  /// Encoded frames per second, when known.
  final double? fps;
}

/// The WebRTC side of a room. Implementations hide the SFU client library;
/// nothing above this interface imports it.
abstract interface class MediaEngine {
  /// Prepare for the room's router capabilities (after joining).
  Future<void> start(Map<String, dynamic> routerCapabilities);

  /// Send a local track; returns the server track id. With [paused] the
  /// track starts switched off (no media sent; the server knows it). With
  /// [simulcast], a camera is sent in three layers (`r0`..`r2`).
  /// [landscape]: which way up its pictures are, when known.
  Future<String> publish(
    MediaStreamTrack track,
    MediaStream stream, {
    required String source,
    bool paused = false,
    bool simulcast = false,
    bool? landscape,
  });

  /// Send [track] as our published track [trackId] from now on; the server
  /// and the viewers notice nothing.
  Future<void> replaceTrack(
    String trackId,
    MediaStreamTrack track, {
    required bool paused,
  });

  /// Stop or start sending a published track locally (saves uplink). The
  /// server side is told separately.
  Future<void> setPaused(String trackId, {required bool paused});

  /// Send only layers `r0..maxLayer` of our simulcast track [trackId]
  /// (switches encodings off without renegotiating). No-op if unknown.
  Future<void> setMaxSendLayer(String trackId, int maxLayer);

  /// Stop sending a published track (closes the producer locally; the
  /// caller owns the capture and stops it).
  Future<void> unpublish(String trackId);

  /// Receive a remote track (resumed and ready to render).
  Future<RemoteMedia> subscribe(String trackId);

  /// Stop receiving.
  Future<void> unsubscribe(RemoteMedia media);

  /// What we receive for [media] (from WebRTC stats).
  Future<InboundVideo> inboundVideo(RemoteMedia media);

  /// The `stats.report` payload without `level`: transports and
  /// every published and subscribed track, from WebRTC stats.
  Future<Map<String, Object?>> statsReport();

  /// What we send for each layer of our track [trackId].
  Future<List<OutboundLayer>> outboundLayers(String trackId);

  /// Publish data topic [topic] over a DataChannel on the send transport:
  /// unordered, no retransmits (`latest` topics). The server is told
  /// (`data.open`) as the channel is set up.
  Future<DataChannelOut> publishData(String topic);

  /// Receive data topic [topic] over a DataChannel on the recv transport
  /// (`data.subscribe` with the transport); [onMessage] gets each batch.
  /// Returns the topic id.
  Future<DataChannelIn> subscribeData(
    String topic,
    void Function(Uint8List message) onMessage,
  );

  /// Close every transport, producer and consumer.
  Future<void> dispose();
}

/// A DataChannel publishing one topic.
abstract interface class DataChannelOut {
  /// Whether the channel is open (else send over the WebSocket).
  bool get isOpen;

  /// Send one message.
  void send(Uint8List message);

  /// Close it.
  Future<void> close();
}

/// A DataChannel receiving one topic.
// ignore: one_member_abstracts — an engine-neutral handle, faked in tests.
abstract interface class DataChannelIn {
  /// Close it.
  Future<void> close();
}
