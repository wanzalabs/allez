import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/workout.dart';
import 'package:allez/allez.dart';

/// What only the coach can do. The server checks the role again.
extension CoachActions on ClassSession {
  /// Starts a rest for everybody. The next set begins after it.
  Future<void> startRest(Duration length) => attempt(() async {
    await _changeWorkout((now) => now.rest(length, room.clock.now()));
    await room.chat.send('Rest ${length.inSeconds} seconds');
  });

  /// Ends the rest early. The set that comes next stays the same.
  Future<void> endRest() =>
      attempt(() => _changeWorkout((now) => now.withoutRest()));

  Future<void> _changeWorkout(Workout Function(Workout now) change) => room
      .shared
      .update(Workout.key, (value) => change(Workout.fromJson(value)).toJson());

  /// Mutes [member], or asks them to unmute: nobody can turn on someone
  /// else's microphone.
  Future<void> toggleMuted(LiveParticipant member) => attempt(() async {
    if (isMuted(member.id)) {
      await room.moderation.askUnmute(LiveTrackKind.audio, userId: member.id);
      tell('Asked ${member.name} to unmute');
    } else {
      await room.moderation.mute(
        member.id,
        LiveTrackKind.audio,
        allowUnmute: true,
      );
      tell('${member.name} is muted');
    }
  });

  /// Nobody who trains can be heard.
  bool get allMuted =>
      trainees.isNotEmpty && trainees.every((m) => isMuted(m.id));

  /// Mutes everyone, or asks them all to unmute if they are.
  Future<void> toggleAllMuted() => attempt(() async {
    if (trainees.isEmpty) {
      tell('Nobody is on camera yet');
    } else if (allMuted) {
      await room.moderation.askUnmute(LiveTrackKind.audio);
      tell('Asked everyone to unmute');
    } else {
      await room.moderation.muteAll(LiveTrackKind.audio, allowUnmute: true);
      tell('Everyone is muted');
    }
  });

  /// Asks [member] to go on camera. Whoever trains already has a camera
  /// that is off: a message is enough.
  Future<void> inviteCamera(LiveParticipant member) => attempt(() async {
    if (member.role == LiveRole.cohost) {
      await room.chat.send(
        '${member.name}, can you turn on your camera?',
        mentions: [member.id],
      );
    } else {
      await room.cohost.invite(member.id);
    }
    tell('Invited ${member.name}');
  });

  Future<void> remove(LiveParticipant member) => attempt(
    () => room.moderation.kick(member.id, ban: const Duration(hours: 1)),
  );

  Future<void> endClass() => attempt(room.moderation.endRoom);
}
