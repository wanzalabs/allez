import 'package:allez/src/core/models.dart';
import 'package:allez/src/core/room_event.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;

/// Moderation part of the reducer (pure): track pause state, mutes,
/// kick and end.

/// Apply a moderation server event; null if [payload] isn't one.
({RoomState state, List<RoomEvent> events})? reduceModeration(
  RoomState s,
  Object payload,
) {
  switch (payload) {
    case wire.TrackUpdatedEvent(
      :final trackId,
      :final paused,
      :final orientation,
      :final rev,
    ):
      final t = s.tracks[trackId];
      // Paused, or (media.set_orientation) turned portrait or landscape.
      final landscape = switch (orientation) {
        wire.Orientation.landscape => true,
        wire.Orientation.portrait => false,
        _ => t?.landscape,
      };
      if (t == null ||
          ((paused ?? t.paused) == t.paused && landscape == t.landscape)) {
        return (state: s.copyWith(revision: rev), events: const []);
      }
      final updated = t.copyWith(paused: paused, landscape: landscape);
      return (
        state: s.copyWith(
          tracks: {...s.tracks, trackId: updated},
          revision: rev,
        ),
        events: [TrackUpdated(updated)],
      );
    case wire.MediaMutedEvent(
      :final kind,
      :final by,
      :final allowUnmute,
      :final rev,
    ):
      return (
        state: s.copyWith(revision: rev ?? s.revision),
        events: [
          MutedByModerator(kindFrom(kind), by: by, allowUnmute: allowUnmute),
        ],
      );
    case wire.MediaUnmuteAllowedEvent(:final kind, :final rev):
      return (
        state: s.copyWith(revision: rev ?? s.revision),
        events: [UnmuteAllowed(kindFrom(kind))],
      );
    case wire.MediaUnmuteAskedEvent(:final kind, :final by, :final rev):
      return (
        state: s.copyWith(revision: rev ?? s.revision),
        events: [UnmuteAsked(kindFrom(kind), by: by)],
      );
    case wire.RoomKickedEvent(:final reason, :final banUntil):
      return (
        state: s,
        events: [
          Kicked(
            reason: reason,
            bannedUntil: banUntil == null
                ? null
                : DateTime.fromMillisecondsSinceEpoch(banUntil),
          ),
        ],
      );
    case wire.RoomEndedEvent():
      return (state: s, events: const [RoomEnded()]);
    default:
      return null;
  }
}

/// Wire audio/video kind → core kind.
LiveTrackKind kindFrom(wire.MediaKindAV k) =>
    k == wire.MediaKindAV.audio ? LiveTrackKind.audio : LiveTrackKind.video;
