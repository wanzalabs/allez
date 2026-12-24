import 'package:allez/src/core/cohost_models.dart';
import 'package:allez/src/core/collab_models.dart';
import 'package:flutter/foundation.dart' show listEquals, mapEquals;
import 'package:meta/meta.dart';

/// A participant's role in the room.
enum LiveRole {
  /// Runs the room.
  host,

  /// Publishes media with the host.
  cohost,

  /// Watches.
  audience,

  /// Invisible observer.
  hidden,
}

/// Audio or video.
enum LiveTrackKind {
  /// Audio.
  audio,

  /// Video.
  video,
}

/// Connection state of the room.
enum LiveConnectionState {
  /// Opening the connection / joining.
  connecting,

  /// In the room.
  connected,

  /// Connection lost; reconnecting automatically (the server keeps our
  /// place for its grace period).
  reconnecting,

  /// Left, or lost for good.
  disconnected,
}

/// Immutable view of a published track.
@immutable
final class LiveTrack {
  /// Creates a track.
  const LiveTrack({
    required this.id,
    required this.ownerId,
    required this.kind,
    required this.source,
    required this.paused,
    this.landscape,
    this.layers = const [],
  });

  /// Server track id.
  final String id;

  /// Publishing participant.
  final String ownerId;

  /// Audio or video.
  final LiveTrackKind kind;

  /// `camera`, `microphone`, `screen`, `custom`.
  final String source;

  /// Paused by its publisher.
  final bool paused;

  /// Video orientation, when known (`true` = landscape).
  final bool? landscape;

  /// Simulcast layers the publisher offers, lowest first (empty = one
  /// stream). Offered, not guaranteed: what a viewer actually gets is
  /// reported by `SubscriptionLayerChanged`.
  final List<LiveLayer> layers;

  /// Copy with changes.
  LiveTrack copyWith({bool? paused, bool? landscape}) => LiveTrack(
    id: id,
    ownerId: ownerId,
    kind: kind,
    source: source,
    paused: paused ?? this.paused,
    landscape: landscape ?? this.landscape,
    layers: layers,
  );

  @override
  bool operator ==(Object other) =>
      other is LiveTrack &&
      other.id == id &&
      other.ownerId == ownerId &&
      other.kind == kind &&
      other.source == source &&
      other.paused == paused &&
      other.landscape == landscape &&
      listEquals(other.layers, layers);

  @override
  int get hashCode => Object.hash(
    id,
    ownerId,
    kind,
    source,
    paused,
    landscape,
    Object.hashAll(layers),
  );
}

/// A quality level the server gives you from your connection,
/// best first.
enum LiveLevel {
  /// Best: the priority track up to full quality, others up to mid.
  l0,

  /// Priority track up to mid, other visible tracks low.
  l1,

  /// Only the priority track, low quality.
  l2,

  /// Still frames (not yet: treated as [l4]).
  l3,

  /// Audio only.
  l4,

  /// Data only (with data tracks).
  l5,
}

/// One simulcast quality of a camera track, lowest first: `r0` about a
/// quarter of the capture size, `r1` half, `r2` full.
enum LiveLayer {
  /// Lowest (about 180p for a 720p camera).
  r0,

  /// Middle (about 360p).
  r1,

  /// Full (720p).
  r2,
}

/// Immutable view of a participant.
@immutable
final class LiveParticipant {
  /// Creates a participant.
  const LiveParticipant({
    required this.id,
    required this.index,
    required this.name,
    required this.role,
    this.reconnecting = false,
    this.meta = const {},
  });

  /// User id.
  final String id;

  /// Small per-room index.
  final int index;

  /// Display name.
  final String name;

  /// Current role.
  final LiveRole role;

  /// Lost their connection; may come back within the grace period.
  final bool reconnecting;

  /// What your app says about them (an avatar, for example): the token's
  /// `meta`, or what they set with `updateSelf`.
  final Map<String, dynamic> meta;

  /// Copy with another name, metadata or both.
  LiveParticipant withProfile({String? name, Map<String, dynamic>? meta}) =>
      LiveParticipant(
        id: id,
        index: index,
        name: name ?? this.name,
        role: role,
        reconnecting: reconnecting,
        meta: meta ?? this.meta,
      );

  /// Copy with a new role.
  LiveParticipant withRole(LiveRole value) => LiveParticipant(
    id: id,
    index: index,
    name: name,
    role: value,
    reconnecting: reconnecting,
    meta: meta,
  );

  /// Copy with a new reconnecting flag.
  LiveParticipant withReconnecting({required bool value}) => LiveParticipant(
    id: id,
    index: index,
    name: name,
    role: role,
    reconnecting: value,
    meta: meta,
  );

  @override
  bool operator ==(Object other) =>
      other is LiveParticipant &&
      other.id == id &&
      other.index == index &&
      other.name == name &&
      other.role == role &&
      other.reconnecting == reconnecting &&
      mapEquals(other.meta, meta);

  @override
  int get hashCode => Object.hash(id, index, name, role, reconnecting);
}

/// The whole room, immutable. Produced only by the reducer.
@immutable
final class RoomState {
  /// Creates a state.
  const RoomState({
    required this.connection,
    this.roomId,
    this.startedAt,
    this.selfId,
    this.capabilities = const {},
    this.participants = const {},
    this.tracks = const {},
    this.shared = const {},
    this.chat = const [],
    this.invites = const {},
    this.revision = 0,
  });

  /// The initial state before joining.
  static const initial = RoomState(connection: LiveConnectionState.connecting);

  /// Connection state.
  final LiveConnectionState connection;

  /// Room id once joined.
  final String? roomId;

  /// When the room started, by the server's clock. For how long it has been
  /// live, compare with `LiveRoom.clock`: this device's clock may be wrong.
  final DateTime? startedAt;

  /// Our own user id once joined.
  final String? selfId;

  /// Our capabilities (wire strings, e.g. `publish:video`).
  final Set<String> capabilities;

  /// Everyone in the room, including us, by user id.
  final Map<String, LiveParticipant> participants;

  /// Published tracks by id.
  final Map<String, LiveTrack> tracks;

  /// Shared room state by key.
  final Map<String, LiveStateEntry> shared;

  /// Recent chat, oldest first (the newest [maxChat] are kept).
  final List<LiveChatMessage> chat;

  /// Pending co-host invitations we can see, by id.
  final Map<String, LiveInvite> invites;

  /// How many chat messages are kept in memory.
  static const maxChat = 200;

  /// Last room revision applied.
  final int revision;

  /// Copy with changes.
  RoomState copyWith({
    LiveConnectionState? connection,
    String? roomId,
    DateTime? startedAt,
    String? selfId,
    Set<String>? capabilities,
    Map<String, LiveParticipant>? participants,
    Map<String, LiveTrack>? tracks,
    Map<String, LiveStateEntry>? shared,
    List<LiveChatMessage>? chat,
    Map<String, LiveInvite>? invites,
    int? revision,
  }) => RoomState(
    connection: connection ?? this.connection,
    roomId: roomId ?? this.roomId,
    startedAt: startedAt ?? this.startedAt,
    selfId: selfId ?? this.selfId,
    capabilities: capabilities ?? this.capabilities,
    participants: participants ?? this.participants,
    tracks: tracks ?? this.tracks,
    shared: shared ?? this.shared,
    chat: chat ?? this.chat,
    invites: invites ?? this.invites,
    revision: revision ?? this.revision,
  );
}
