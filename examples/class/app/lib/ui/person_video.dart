import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// Someone's camera, or their initials while it is off.
class PersonVideo extends StatelessWidget {
  const PersonVideo({
    required this.session,
    required this.person,
    this.avatarSize = 44,
    this.label = true,
    this.cover = true,
    super.key,
  });

  final ClassSession session;
  final LiveParticipant person;
  final double avatarSize;

  /// Say "Camera off" under the initials.
  final bool label;
  final bool cover;

  @override
  Widget build(BuildContext context) {
    final room = session.room;
    final placeholder = _CameraOff(
      name: person.name,
      size: avatarSize,
      text: !label
          ? null
          : person.reconnecting
          ? 'Reconnecting…'
          : 'Camera off',
    );
    if (person.id == session.state.selfId) {
      final mine = room.local.camera.value;
      return mine == null || !session.cameraOn
          ? placeholder
          : LiveVideoView(
              mine,
              mirror: room.local.cameraFacesFront,
              cover: cover,
            );
    }
    final track = session.cameraOf(person.id);
    if (track == null || person.reconnecting) return placeholder;
    return RemoteVideoView(
      key: ValueKey(track.id),
      room: room,
      trackId: track.id,
      cover: cover,
      placeholder: const ColoredBox(color: Palette.control),
    );
  }
}

class _CameraOff extends StatelessWidget {
  const _CameraOff({
    required this.name,
    required this.size,
    required this.text,
  });

  final String name;
  final double size;
  final String? text;

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: const Color(0xFF18181B),
    child: Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        spacing: 4,
        children: [
          Avatar(name, size: size, color: Palette.avatar),
          if (text case final text?)
            Text(text, style: font(10, color: Palette.muted)),
        ],
      ),
    ),
  );
}

/// What the class looks at, over the whole phone: the coach, whoever is in
/// the spotlight, or a shared screen.
class BigVideo extends StatelessWidget {
  const BigVideo({required this.session, super.key});

  final ClassSession session;

  @override
  Widget build(BuildContext context) {
    if (session.sharedScreen case final screen?) {
      return SharedScreen(session: session, track: screen);
    }
    final person = session.onStage;
    if (person == null) return const _WaitingForCoach();
    return WholeVideo(session: session, person: person, avatarSize: 88);
  }
}

/// A shared screen, whole: its edges matter.
class SharedScreen extends StatelessWidget {
  const SharedScreen({required this.session, required this.track, super.key});

  final ClassSession session;
  final LiveTrack track;

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: Palette.background,
    child: RemoteVideoView(
      key: ValueKey(track.id),
      room: session.room,
      trackId: track.id,
      cover: false,
    ),
  );
}

/// Someone's camera in a large place. It fills the place, unless the phone
/// is held the other way: then filling would cut off most of the picture, so
/// it is shown whole.
class WholeVideo extends StatelessWidget {
  const WholeVideo({
    required this.session,
    required this.person,
    this.avatarSize = 44,
    super.key,
  });

  /// From this height on, a place counts as large.
  static const large = 200.0;

  final ClassSession session;
  final LiveParticipant person;
  final double avatarSize;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final lies = session.cameraOf(person.id)?.landscape;
      return PersonVideo(
        session: session,
        person: person,
        avatarSize: avatarSize,
        cover:
            box.maxHeight < large ||
            lies == null ||
            lies == box.maxWidth > box.maxHeight,
      );
    },
  );
}

class _WaitingForCoach extends StatelessWidget {
  const _WaitingForCoach();

  @override
  Widget build(BuildContext context) => Center(
    child: Text(
      'Waiting for the coach…',
      style: font(14, color: Palette.muted),
    ),
  );
}
