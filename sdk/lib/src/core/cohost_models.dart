import 'package:meta/meta.dart';

/// Request (audience asks to co-host) or invite (host side asks).
enum LiveInviteKind {
  /// An audience member asks to co-host.
  request,

  /// Someone with the `invite` capability asks an audience member.
  invite,
}

/// How an invitation ended.
enum LiveInviteStatus {
  /// Accepted: the requester or invitee is now a co-host.
  accepted,

  /// Refused.
  refused,

  /// Withdrawn, or a party left.
  cancelled,

  /// Not answered in time.
  timeout,

  /// Accepted but could not be applied (e.g. co-host limit).
  failed,
}

/// A pending co-host invitation we can see.
@immutable
final class LiveInvite {
  /// Creates an invitation.
  const LiveInvite({
    required this.id,
    required this.kind,
    required this.from,
    required this.expiresAt,
    this.to,
    this.message,
  });

  /// Server id.
  final String id;

  /// Request or invite.
  final LiveInviteKind kind;

  /// Who asked.
  final String from;

  /// Who is asked (invites only).
  final String? to;

  /// Optional note.
  final String? message;

  /// When it times out.
  final DateTime expiresAt;

  @override
  bool operator ==(Object other) => other is LiveInvite && other.id == id;

  @override
  int get hashCode => id.hashCode;
}
