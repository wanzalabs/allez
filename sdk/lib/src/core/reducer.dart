import 'package:allez/src/core/cohost_reducer.dart';
import 'package:allez/src/core/collab_reducer.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/core/moderation_reducer.dart';
import 'package:allez/src/core/room_event.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;

/// Input to the reducer.
sealed class RoomAction {
  const RoomAction();
}

/// The `room.join` reply arrived (first join or a reconnect).
final class JoinedAction extends RoomAction {
  /// Creates the action.
  const JoinedAction(this.result);

  /// Server reply to `room.join`.
  final wire.RoomJoinResult result;
}

/// A server event arrived (already decoded).
final class ServerEventAction extends RoomAction {
  /// Creates the action.
  const ServerEventAction(this.type, this.payload);

  /// Message type `t` (several types share one payload class).
  final String type;

  /// Generated payload class (e.g. `ParticipantJoinedEvent`).
  final Object payload;
}

/// Our connection dropped; the SDK is reconnecting.
final class ReconnectingAction extends RoomAction {
  /// Creates the action.
  const ReconnectingAction();
}

/// Older chat was loaded with `chat.history`.
final class ChatHistoryAction extends RoomAction {
  /// Creates the action.
  const ChatHistoryAction(this.messages);

  /// Messages older than the ones we have, oldest first.
  final List<wire.ChatMessage> messages;
}

/// The connection ended for good.
final class DisconnectedAction extends RoomAction {
  /// Creates the action.
  const DisconnectedAction(this.reason);

  /// Why.
  final String reason;
}

/// Result of one reduction.
typedef Reduction = ({RoomState state, List<RoomEvent> events});

/// Pure: (state, action) → (new state, events). Never mutates its input.
Reduction reduce(RoomState state, RoomAction action) => switch (action) {
  JoinedAction(:final result) => _joined(state, result),
  ServerEventAction(:final type, :final payload) => _event(
    state,
    type,
    payload,
  ),
  ChatHistoryAction(:final messages) => (
    state: withOlderChat(state, messages),
    events: const [],
  ),
  ReconnectingAction() =>
    state.connection == LiveConnectionState.reconnecting
        ? (state: state, events: const [])
        : (
            state: state.copyWith(connection: LiveConnectionState.reconnecting),
            events: const [
              ConnectionStateChanged(LiveConnectionState.reconnecting),
            ],
          ),
  DisconnectedAction(:final reason) => (
    state: state.copyWith(connection: LiveConnectionState.disconnected),
    events: [
      ConnectionStateChanged(LiveConnectionState.disconnected, reason: reason),
    ],
  ),
};

const _connected = ConnectionStateChanged(LiveConnectionState.connected);

Reduction _joined(RoomState previous, wire.RoomJoinResult r) {
  final firstJoin = previous.selfId == null;
  final diff = r.diff;
  if (!firstJoin && r.resumed && diff != null) return _resume(previous, diff);

  final snap = r.snapshot;
  final next = RoomState(
    connection: LiveConnectionState.connected,
    roomId: r.room.id,
    startedAt: switch (r.room.startedAt) {
      final ms? => DateTime.fromMillisecondsSinceEpoch(ms),
      null => null,
    },
    selfId: r.self.userId,
    capabilities: r.self.caps.toSet(),
    participants: {
      for (final p in snap?.participants ?? const <wire.Participant>[])
        p.userId: participantFrom(p),
    },
    tracks: {
      for (final t in snap?.tracks ?? const <wire.Track>[])
        t.trackId: trackFrom(t),
    },
    shared: sharedFrom(snap),
    chat: chatFromSnapshot(snap),
    invites: invitesFrom(snap),
    revision: snap?.rev ?? 0,
  );
  return (
    state: next,
    events: [
      _connected,
      ..._rebase(firstJoin ? null : previous, next),
      if (!firstJoin) ...rebaseCollab(previous, next),
    ],
  );
}

/// Events that turn [old] into [next] (what the app missed while away).
List<RoomEvent> _rebase(RoomState? old, RoomState next) {
  final self = next.selfId;
  final oldParticipants = old?.participants ?? const {};
  final oldTracks = old?.tracks ?? const {};
  return [
    for (final t in oldTracks.values)
      if (!next.tracks.containsKey(t.id)) TrackUnpublished(t),
    for (final p in oldParticipants.values)
      if (!next.participants.containsKey(p.id)) ParticipantLeft(p),
    for (final p in next.participants.values)
      if (p.id != self && !oldParticipants.containsKey(p.id))
        ParticipantJoined(p),
    for (final t in next.tracks.values)
      if (t.ownerId != self && !oldTracks.containsKey(t.id)) TrackPublished(t),
  ];
}

/// Apply the missed events in order.
Reduction _resume(RoomState previous, List<wire.Envelope> diff) {
  var state = previous.copyWith(connection: LiveConnectionState.connected);
  final events = <RoomEvent>[_connected];
  for (final env in diff) {
    final decoder = wire.serverMessageDecoders[env.t];
    if (decoder == null) continue;
    final step = _event(state, env.t, decoder(env.d));
    state = step.state;
    events.addAll(step.events);
  }
  return (state: state, events: events);
}

Reduction _event(RoomState s, String type, Object payload) {
  switch (payload) {
    case wire.ParticipantJoinedEvent(:final participant, :final rev):
      final p = participantFrom(participant);
      return (
        state: s.copyWith(
          participants: {...s.participants, p.id: p},
          revision: rev,
        ),
        events: [if (p.id != s.selfId) ParticipantJoined(p)],
      );
    case wire.ParticipantRefEvent(:final userId, :final rev):
      final p = s.participants[userId];
      final reconnecting = type == wire.MessageTypes.participantReconnecting;
      if (p == null || p.reconnecting == reconnecting) {
        return (state: s.copyWith(revision: rev), events: const []);
      }
      final updated = p.withReconnecting(value: reconnecting);
      return (
        state: s.copyWith(
          participants: {...s.participants, userId: updated},
          revision: rev,
        ),
        events: [
          if (userId != s.selfId)
            reconnecting
                ? ParticipantReconnecting(updated)
                : ParticipantReconnected(updated),
        ],
      );
    case wire.ParticipantUpdatedEvent(
      :final userId,
      :final changes,
      :final rev,
    ):
      final updated = s.participants[userId]?.withProfile(
        name: changes.name,
        meta: changes.meta,
      );
      return (
        state: s.copyWith(
          participants: updated == null
              ? null
              : {...s.participants, userId: updated},
          revision: rev,
        ),
        events: [if (updated != null) ParticipantUpdated(updated)],
      );
    case wire.ParticipantLeftEvent(:final userId, :final rev):
      final p = s.participants[userId];
      if (p == null) {
        return (state: s.copyWith(revision: rev), events: const []);
      }
      return (
        state: s.copyWith(
          participants: {...s.participants}..remove(userId),
          revision: rev,
        ),
        events: [ParticipantLeft(p)],
      );
    case wire.TrackPublishedEvent(:final track, :final rev):
      final t = trackFrom(track);
      return (
        state: s.copyWith(tracks: {...s.tracks, t.id: t}, revision: rev),
        events: [if (t.ownerId != s.selfId) TrackPublished(t)],
      );
    case wire.TrackUnpublishedEvent(:final trackId, :final rev):
      final t = s.tracks[trackId];
      if (t == null) {
        return (state: s.copyWith(revision: rev), events: const []);
      }
      return (
        state: s.copyWith(
          tracks: {...s.tracks}..remove(trackId),
          revision: rev,
        ),
        events: [TrackUnpublished(t)],
      );
    default:
      return reduceCollab(s, type, payload) ??
          reduceCohost(s, payload) ??
          reduceModeration(s, payload) ??
          (state: s, events: const []);
  }
}

/// Wire participant → core model.
LiveParticipant participantFrom(wire.Participant p) => LiveParticipant(
  id: p.userId,
  index: p.idx,
  name: p.name,
  role: roleFrom(p.role),
  reconnecting: p.reconnecting ?? false,
  meta: p.meta ?? const {},
);

/// Wire role → core role (unknown roles from a newer server count as audience).
LiveRole roleFrom(wire.Role r) => switch (r) {
  wire.Role.host => LiveRole.host,
  wire.Role.cohost => LiveRole.cohost,
  wire.Role.hidden => LiveRole.hidden,
  wire.Role.audience || wire.Role.$unknown => LiveRole.audience,
};

/// Wire track → core model.
LiveTrack trackFrom(wire.Track t) => LiveTrack(
  id: t.trackId,
  ownerId: t.owner,
  kind: t.kind == wire.TrackKind.audio
      ? LiveTrackKind.audio
      : LiveTrackKind.video,
  source: t.source,
  paused: t.paused,
  landscape: switch (t.orientation) {
    wire.Orientation.landscape => true,
    wire.Orientation.portrait => false,
    _ => null,
  },
  layers: [
    for (final l in t.layers ?? const <wire.Layer>[])
      if (layerFrom(l.id) case final layer?) layer,
  ],
);

/// Wire layer id → core layer (unknown ids from a newer server: null).
LiveLayer? layerFrom(wire.LayerId? id) => switch (id) {
  wire.LayerId.r0 => LiveLayer.r0,
  wire.LayerId.r1 => LiveLayer.r1,
  wire.LayerId.r2 => LiveLayer.r2,
  _ => null,
};
