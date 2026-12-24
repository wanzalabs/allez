import 'package:allez/src/api/live_room.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/ui/live_video_view.dart';
import 'package:allez/src/ui/on_camera.dart';
import 'package:allez/src/ui/remote_video_view.dart';
import 'package:flutter/material.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart' show MediaStream;

/// Builds what a tile shows while there is no video.
typedef PlaceholderBuilder =
    Widget Function(BuildContext context, LiveParticipant participant);

/// One person: their camera when it is on, else a placeholder
/// (initials and name); their name, a muted microphone, and
/// "reconnecting". Others' video goes through [RemoteVideoView], so the
/// tile's size picks the quality the server sends.
class LiveParticipantTile extends StatelessWidget {
  /// Creates the tile.
  const LiveParticipantTile({
    required this.room,
    required this.participantId,
    this.cover = true,
    this.showName = true,
    this.showSpeaking = true,
    this.placeholderBuilder,
    @visibleForTesting this.localVideo,
    super.key,
  });

  /// The room.
  final LiveRoom room;

  /// Whose tile it is.
  final String participantId;

  /// Fill the tile (crop) instead of fitting the video inside it.
  final bool cover;

  /// Show the name and badges.
  final bool showName;

  /// A ring while the person is speaking.
  final bool showSpeaking;

  /// The ring's key, for finding it in tests.
  static const Key speakingKey = ValueKey('allez-speaking');

  /// Your own placeholder (e.g. a profile picture); initials by default.
  final PlaceholderBuilder? placeholderBuilder;

  /// Renders your own camera (tests replace the WebRTC renderer).
  final Widget Function(MediaStream stream)? localVideo;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: room.state,
    builder: (context, s, _) {
      final p = s.participants[participantId];
      if (p == null) return const SizedBox.shrink();
      final placeholder =
          placeholderBuilder?.call(context, p) ?? InitialsPlaceholder(p);
      final camera = cameraOf(s, participantId);
      final Widget video;
      if (participantId == s.selfId) {
        video = ValueListenableBuilder(
          valueListenable: room.local.camera,
          builder: (context, stream, _) =>
              stream == null || !room.local.cameraEnabled
              ? placeholder
              : (localVideo?.call(stream) ??
                    LiveVideoView(
                      stream,
                      mirror: room.local.cameraFacesFront,
                      cover: cover,
                    )),
        );
      } else if (camera != null && !camera.paused) {
        // A landscape stream in a portrait tile (or the other way round) is
        // fitted with black bars instead of cropped: cropping would cut
        // most of the picture away.
        video = LayoutBuilder(
          builder: (context, box) {
            final tilePortrait = box.maxHeight > box.maxWidth;
            final mismatch =
                camera.landscape != null && camera.landscape == tilePortrait;
            return ColoredBox(
              color: const Color(0xFF000000),
              child: RemoteVideoView(
                room: room,
                trackId: camera.id,
                cover: cover && !mismatch,
                placeholder: placeholder,
              ),
            );
          },
        );
      } else {
        video = placeholder;
      }
      return ClipRect(
        child: Stack(
          fit: StackFit.expand,
          children: [
            video,
            if (showName)
              Positioned(
                left: 6,
                bottom: 6,
                right: 6,
                child: _NameBadge(p, micOff: micOffOf(s, participantId)),
              ),
            if (p.reconnecting)
              const Positioned(top: 6, left: 6, child: _Chip('reconnecting…')),
            if (showSpeaking) _SpeakingRing(room, participantId),
          ],
        ),
      );
    },
  );
}

/// A ring around the tile while its person speaks.
class _SpeakingRing extends StatelessWidget {
  const _SpeakingRing(this.room, this.participantId);

  final LiveRoom room;
  final String participantId;

  @override
  Widget build(BuildContext context) => Positioned.fill(
    child: IgnorePointer(
      child: ValueListenableBuilder(
        valueListenable: room.speakers,
        builder: (context, speakers, _) => !speakers.isSpeaking(participantId)
            ? const SizedBox.shrink()
            : Semantics(
                key: LiveParticipantTile.speakingKey,
                label: 'speaking',
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border.all(
                      color: const Color(0xFF34C759),
                      width: 3,
                    ),
                  ),
                ),
              ),
      ),
    ),
  );
}

/// Initials on a colour from the user id, and the name.
class InitialsPlaceholder extends StatelessWidget {
  /// Creates the placeholder for [participant].
  const InitialsPlaceholder(this.participant, {super.key});

  /// Whose placeholder it is.
  final LiveParticipant participant;

  /// Up to two initials of [name] (or its first letter).
  static String initials(String name) {
    final words = name.trim().split(RegExp(r'\s+')).where((w) => w.isNotEmpty);
    final letters = words.take(2).map((w) => w.characters.first.toUpperCase());
    return letters.isEmpty ? '?' : letters.join();
  }

  @override
  Widget build(BuildContext context) {
    final hue = (participant.id.hashCode % 360).abs().toDouble();
    return ColoredBox(
      color: HSLColor.fromAHSL(1, hue, 0.35, 0.25).toColor(),
      child: Center(
        child: LayoutBuilder(
          builder: (context, c) {
            final size = (c.biggest.shortestSide * 0.4).clamp(24.0, 120.0);
            return Container(
              width: size,
              height: size,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: HSLColor.fromAHSL(1, hue, 0.45, 0.45).toColor(),
              ),
              child: Text(
                initials(participant.name),
                style: TextStyle(
                  color: Colors.white,
                  fontSize: size * 0.4,
                  fontWeight: FontWeight.w600,
                ),
              ),
            );
          },
        ),
      ),
    );
  }
}

class _NameBadge extends StatelessWidget {
  const _NameBadge(this.p, {required this.micOff});

  final LiveParticipant p;
  final bool micOff;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Flexible(child: _Chip(p.name)),
      if (micOff) ...[
        const SizedBox(width: 4),
        const _Chip.icon(Icons.mic_off, semantics: 'microphone off'),
      ],
    ],
  );
}

class _Chip extends StatelessWidget {
  const _Chip(this.text) : icon = null, semantics = null;
  const _Chip.icon(IconData this.icon, {required this.semantics}) : text = null;

  final String? text;
  final IconData? icon;
  final String? semantics;

  @override
  Widget build(BuildContext context) => DecoratedBox(
    decoration: BoxDecoration(
      color: Colors.black54,
      borderRadius: BorderRadius.circular(4),
    ),
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
      child: icon != null
          ? Icon(icon, size: 14, color: Colors.white, semanticLabel: semantics)
          : Text(
              text!,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: Colors.white, fontSize: 12),
            ),
    ),
  );
}
