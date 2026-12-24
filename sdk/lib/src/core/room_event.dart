import 'package:allez/src/core/cohost_models.dart';
import 'package:allez/src/core/collab_models.dart';
import 'package:allez/src/core/models.dart';

/// Something that happened in the room. Exhaustively switchable.
sealed class RoomEvent {
  const RoomEvent();
}

/// Connection state changed.
final class ConnectionStateChanged extends RoomEvent {
  /// Creates the event.
  const ConnectionStateChanged(this.state, {this.reason});

  /// New state.
  final LiveConnectionState state;

  /// Why, when disconnected.
  final String? reason;
}

/// Someone joined.
final class ParticipantJoined extends RoomEvent {
  /// Creates the event.
  const ParticipantJoined(this.participant);

  /// Who.
  final LiveParticipant participant;
}

/// Someone lost their connection; they may come back.
final class ParticipantReconnecting extends RoomEvent {
  /// Creates the event.
  const ParticipantReconnecting(this.participant);

  /// Who.
  final LiveParticipant participant;
}

/// Someone came back after losing their connection.
final class ParticipantReconnected extends RoomEvent {
  /// Creates the event.
  const ParticipantReconnected(this.participant);

  /// Who.
  final LiveParticipant participant;
}

/// Someone left.
final class ParticipantLeft extends RoomEvent {
  /// Creates the event.
  const ParticipantLeft(this.participant);

  /// Who.
  final LiveParticipant participant;
}

/// A track was published by a remote participant.
final class TrackPublished extends RoomEvent {
  /// Creates the event.
  const TrackPublished(this.track);

  /// The track.
  final LiveTrack track;
}

/// A track went away.
final class TrackUnpublished extends RoomEvent {
  /// Creates the event.
  const TrackUnpublished(this.track);

  /// The track.
  final LiveTrack track;
}

/// A shared state key was created, changed, or deleted (`entry == null`).
final class SharedStateChanged extends RoomEvent {
  /// Creates the event.
  const SharedStateChanged(this.key, this.entry);

  /// The key.
  final String key;

  /// The new entry, or null when deleted.
  final LiveStateEntry? entry;
}

/// A chat message arrived (including our own, echoed by the server).
final class ChatMessageReceived extends RoomEvent {
  /// Creates the event.
  const ChatMessageReceived(this.message);

  /// The message.
  final LiveChatMessage message;
}

/// A moderator deleted a chat message.
final class ChatMessageDeleted extends RoomEvent {
  /// Creates the event.
  const ChatMessageDeleted(this.messageId);

  /// Its id.
  final String messageId;
}

/// A moderator cleared the chat.
final class ChatCleared extends RoomEvent {
  /// Creates the event.
  const ChatCleared();
}

/// A co-host invitation we can see was created (a request to answer, an
/// invite for us, or our own).
final class InviteReceived extends RoomEvent {
  /// Creates the event.
  const InviteReceived(this.invite);

  /// The invitation.
  final LiveInvite invite;
}

/// A co-host invitation ended.
final class InviteUpdated extends RoomEvent {
  /// Creates the event.
  const InviteUpdated(this.inviteId, this.status, {this.by, this.reason});

  /// Which invitation.
  final String inviteId;

  /// How it ended.
  final LiveInviteStatus status;

  /// Who ended it (null = the server).
  final String? by;

  /// Machine-readable reason, e.g. `cohost_limit`.
  final String? reason;
}

/// Someone's name or metadata changed (including ours).
final class ParticipantUpdated extends RoomEvent {
  /// Creates the event.
  const ParticipantUpdated(this.participant);

  /// The participant, as they are now.
  final LiveParticipant participant;
}

/// Someone's role changed (including ours).
final class RoleChanged extends RoomEvent {
  /// Creates the event.
  const RoleChanged(this.participant);

  /// The participant with the new role.
  final LiveParticipant participant;
}

/// A track was paused or resumed by its publisher (or a moderator's mute).
final class TrackUpdated extends RoomEvent {
  /// Creates the event.
  const TrackUpdated(this.track);

  /// The track, with its new `paused` state.
  final LiveTrack track;
}

/// A moderator muted our audio or video. The SDK already stopped sending.
final class MutedByModerator extends RoomEvent {
  /// Creates the event.
  const MutedByModerator(
    this.kind, {
    required this.by,
    required this.allowUnmute,
  });

  /// Audio, or video (camera and screen).
  final LiveTrackKind kind;

  /// The moderator.
  final String by;

  /// Whether we may switch it back on ourselves.
  final bool allowUnmute;
}

/// A moderator allowed us to switch [kind] back on (it stays off until we
/// do).
final class UnmuteAllowed extends RoomEvent {
  /// Creates the event.
  const UnmuteAllowed(this.kind);

  /// Audio or video.
  final LiveTrackKind kind;
}

/// A moderator asks us to switch [kind] on. It stays off until we do: show
/// the person the question.
final class UnmuteAsked extends RoomEvent {
  /// Creates the event.
  const UnmuteAsked(this.kind, {required this.by});

  /// Audio or video.
  final LiveTrackKind kind;

  /// The moderator.
  final String by;
}

/// We were removed from the room. The room disconnects and does not
/// reconnect.
final class Kicked extends RoomEvent {
  /// Creates the event.
  const Kicked({this.reason, this.bannedUntil});

  /// Shown to the user, if the moderator gave one.
  final String? reason;

  /// When the ban ends; null = may rejoin now.
  final DateTime? bannedUntil;
}

/// The host ended the room. The room disconnects and does not reconnect.
final class RoomEnded extends RoomEvent {
  /// Creates the event.
  const RoomEnded();
}

/// The quality we actually receive for a subscribed track changed.
final class SubscriptionLayerChanged extends RoomEvent {
  /// Creates the event.
  const SubscriptionLayerChanged(this.trackId, this.layer, this.reason);

  /// The track.
  final String trackId;

  /// The layer now received; null = no video (e.g. the publisher paused).
  final LiveLayer? layer;

  /// Why: `bandwidth`, `preference` (our cap), `publisher`, or `visibility`.
  final String reason;
}

/// The server changed your quality level (your connection, or the data
/// saver).
final class LevelChanged extends RoomEvent {
  /// Creates the event.
  const LevelChanged(this.level);

  /// The new level.
  final LiveLevel level;
}
