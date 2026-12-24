import 'package:allez/src/api/derived.dart';
import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/core/cohost_models.dart';
import 'package:allez/src/core/cohost_reducer.dart' show statusFrom;
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:flutter/foundation.dart';

/// Co-hosting: ask to go on camera, invite others, answer.
///
/// The server decides: an accepted invitation changes the role on the
/// server, and every participant receives `RoleChanged`.
final class RoomCohost {
  /// Created by `LiveRoom`.
  RoomCohost(this._port);

  final RoomPort _port;
  late final DerivedListenable<Map<String, LiveInvite>> _invites =
      DerivedListenable(_port.state, (s) => s.invites);

  /// Pending invitations we can see (ours, ones for us, ones to answer).
  ValueListenable<Map<String, LiveInvite>> get invites => _invites;

  /// As an audience member, ask to co-host. Returns the invitation id
  /// (an existing pending request is returned again).
  Future<String> request({String? message}) => _create({
    'kind': 'cohost_request',
    'message': ?message,
  });

  /// Invite an audience member to co-host (needs the `invite` capability).
  Future<String> invite(String userId, {String? message}) => _create({
    'kind': 'cohost_invite',
    'to': userId,
    'message': ?message,
  });

  /// Accept an invitation (a request we may answer, or an invite for us).
  /// Returns its final status: `accepted`, or `failed` when the co-host
  /// limit is reached.
  Future<LiveInviteStatus> accept(String inviteId) =>
      _respond(inviteId, accept: true);

  /// Refuse an invitation. Returns its final status.
  Future<LiveInviteStatus> refuse(String inviteId) =>
      _respond(inviteId, accept: false);

  /// Withdraw an invitation we sent. Returns its final status.
  Future<LiveInviteStatus> cancel(String inviteId) =>
      _close(wire.MessageTypes.inviteCancel, {'invite_id': inviteId});

  /// As a co-host, go back to watching. The server stops your camera,
  /// microphone and screen; everyone gets `RoleChanged`.
  Future<void> stepDown() => _signal().request<wire.Empty>(
    wire.MessageTypes.roleSet,
    {'user_id': _port.state.value.selfId, 'role': 'audience'},
  );

  Future<String> _create(Map<String, dynamic> payload) async {
    final reply = await _signal().request<wire.InviteResult>(
      wire.MessageTypes.inviteCreate,
      payload,
    );
    return reply.invite.inviteId;
  }

  Future<LiveInviteStatus> _respond(String inviteId, {required bool accept}) =>
      _close(wire.MessageTypes.inviteRespond, {
        'invite_id': inviteId,
        'accept': accept,
      });

  /// Answer or cancel; the server replies with the closed invitation.
  Future<LiveInviteStatus> _close(
    String type,
    Map<String, dynamic> payload,
  ) async {
    final reply = await _signal().request<wire.InviteResult>(type, payload);
    return statusFrom(reply.invite.status);
  }

  SignalClient _signal() =>
      _port.signal ?? (throw const NotConnectedException());
}
