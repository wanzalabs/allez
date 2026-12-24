import 'package:allez/src/core/cohost_models.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/core/reducer.dart' show roleFrom;
import 'package:allez/src/core/room_event.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;

/// Co-host invitations and role changes part of the reducer (pure).

/// Apply an invite/role server event; null if [payload] isn't one.
({RoomState state, List<RoomEvent> events})? reduceCohost(
  RoomState s,
  Object payload,
) {
  switch (payload) {
    case wire.InviteCreatedEvent(:final invite, :final rev):
      final i = inviteFrom(invite);
      final known = s.invites.containsKey(i.id);
      return (
        state: s.copyWith(
          invites: {...s.invites, i.id: i},
          revision: rev ?? s.revision,
        ),
        events: [if (!known) InviteReceived(i)],
      );
    case wire.InviteUpdatedEvent(
      :final inviteId,
      :final status,
      :final by,
      :final reason,
      :final rev,
    ):
      return (
        state: s.copyWith(
          invites: {...s.invites}..remove(inviteId),
          revision: rev ?? s.revision,
        ),
        events: [
          InviteUpdated(
            inviteId,
            statusFrom(status),
            by: by == 'server' ? null : by,
            reason: reason,
          ),
        ],
      );
    case wire.RoleChangedEvent(
      :final userId,
      :final role,
      :final caps,
      :final rev,
    ):
      final p = s.participants[userId];
      final updated = p?.withRole(roleFrom(role));
      return (
        state: s.copyWith(
          participants: updated == null
              ? null
              : {...s.participants, userId: updated},
          capabilities: userId == s.selfId ? caps.toSet() : null,
          revision: rev,
        ),
        events: [if (updated != null) RoleChanged(updated)],
      );
    default:
      return null;
  }
}

/// Invitations from a join snapshot (only those we may see).
Map<String, LiveInvite> invitesFrom(wire.Snapshot? snap) => {
  for (final i in snap?.invites ?? const <wire.Invite>[])
    i.inviteId: inviteFrom(i),
};

/// Wire invitation → core model.
LiveInvite inviteFrom(wire.Invite i) => LiveInvite(
  id: i.inviteId,
  kind: i.kind == wire.InviteKind.cohostRequest
      ? LiveInviteKind.request
      : LiveInviteKind.invite,
  from: i.from,
  to: i.to,
  message: i.message,
  expiresAt: DateTime.fromMillisecondsSinceEpoch(i.expiresAt, isUtc: true),
);

/// Wire status → core status (pending never arrives in an update).
LiveInviteStatus statusFrom(wire.InviteStatus s) => switch (s) {
  wire.InviteStatus.accepted => LiveInviteStatus.accepted,
  wire.InviteStatus.refused => LiveInviteStatus.refused,
  wire.InviteStatus.timeout => LiveInviteStatus.timeout,
  wire.InviteStatus.failed => LiveInviteStatus.failed,
  wire.InviteStatus.cancelled ||
  wire.InviteStatus.pending ||
  wire.InviteStatus.$unknown => LiveInviteStatus.cancelled,
};
