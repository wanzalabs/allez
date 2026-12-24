import 'package:live_class/session/class_session.dart';
import 'package:allez/allez.dart';

/// Who leads the class, and who is large on every phone. A host picks the
/// large one in the Studio, which writes the room's scene; recordings and
/// restreams follow the same one.
extension Stage on ClassSession {
  /// The hosts who are on camera.
  Iterable<LiveParticipant> get hostsOnAir =>
      _hosts.where((h) => cameraOf(h.id) != null);

  Iterable<LiveParticipant> get _hosts =>
      state.participants.values.where((p) => p.role == LiveRole.host);

  /// The coach of this class. Another host may be on air beside them, or only
  /// look after the live from the Studio, without a camera.
  LiveParticipant? get coach {
    bool leads(LiveParticipant h) => h.name == info.coach;
    return hostsOnAir.where(leads).firstOrNull ??
        hostsOnAir.firstOrNull ??
        _hosts.where(leads).firstOrNull ??
        _hosts.firstOrNull;
  }

  Scene get _scene => Scene.parse(room.shared[sceneKey]?.value);

  /// The screen someone shares. It is large, unless a host chose a person
  /// instead: the spotlight is for cameras.
  LiveTrack? get sharedScreen => _scene.layout == SceneLayout.spotlight
      ? null
      : state.tracks.values
            .where(
              (t) =>
                  t.source == 'screen' &&
                  !t.paused &&
                  state.participants.containsKey(t.ownerId),
            )
            .firstOrNull;

  /// The person in the spotlight, while they are on camera.
  LiveParticipant? get spotlit {
    final scene = _scene;
    if (scene.layout != SceneLayout.spotlight) return null;
    final sends = state.tracks.values.any(
      (t) => t.ownerId == scene.focus && t.source == 'camera',
    );
    return sends ? state.participants[scene.focus] : null;
  }

  /// The person who is large for the members; none beside a shared screen.
  LiveParticipant? get onStage =>
      sharedScreen == null ? spotlit ?? coach : null;
}
