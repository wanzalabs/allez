import 'package:allez/src/core/models.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// One local capture we publish. Kept so it can be republished after a
/// reconnect (the server-side track dies with the old connection).
/// Internal.
final class Publication {
  /// Creates a publication.
  Publication(this.track, this.stream, this.source, this.trackId);

  /// What is sent now; another one after switching the camera.
  MediaStreamTrack track;

  /// The stream [track] is in.
  MediaStream stream;

  /// `camera`, `microphone` or `screen`.
  final String source;

  /// The server's id for it.
  String trackId;

  /// Switched off (by us, or by a moderator's mute). Survives republish.
  bool paused = false;

  /// The orientation the server knows for [trackId]; null = none.
  bool? sentLandscape;

  /// Whether it is audio or video.
  bool isKind(LiveTrackKind kind) =>
      (source == 'microphone') == (kind == LiveTrackKind.audio);
}
