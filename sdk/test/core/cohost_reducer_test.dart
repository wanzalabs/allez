import 'package:allez/allez.dart';
import 'package:allez/src/core/reducer.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:flutter_test/flutter_test.dart';

wire.Participant _p(String id, wire.Role role) => wire.Participant(
  userId: id,
  idx: 0,
  name: id,
  role: role,
  media: const wire.MediaFlags(cam: false, mic: false),
  tracks: const [],
  joinedAt: 1,
);

RoomState _joined() => reduce(
  RoomState.initial,
  JoinedAction(
    wire.RoomJoinResult(
      sessionId: 's',
      self: const wire.SelfInfo(
        userId: 'me',
        idx: 0,
        role: wire.Role.audience,
        caps: ['subscribe', 'chat:send'],
      ),
      room: const wire.RoomInfo(
        id: 'r',
        status: wire.RoomStatus.live,
        policy: wire.RoomPolicy(),
      ),
      serverTime: 1,
      resumed: false,
      snapshot: wire.Snapshot(
        rev: 1,
        participants: [
          _p('me', wire.Role.audience),
          _p('host', wire.Role.host),
        ],
        state: const {},
        tracks: const [],
        invites: const [],
        chatTail: const [],
      ),
    ),
  ),
).state;

const _invite = wire.Invite(
  inviteId: 'i1',
  kind: wire.InviteKind.cohostRequest,
  from: 'me',
  status: wire.InviteStatus.pending,
  createdAt: 1,
  expiresAt: 61000,
);

void main() {
  test('invites are deduplicated by id and removed when updated', () {
    final created = reduce(
      _joined(),
      const ServerEventAction(
        'invite.created',
        wire.InviteCreatedEvent(invite: _invite, rev: 2),
      ),
    );
    expect(created.state.invites.keys, ['i1']);
    expect(created.events.single, isA<InviteReceived>());

    final again = reduce(
      created.state,
      const ServerEventAction(
        'invite.created',
        wire.InviteCreatedEvent(invite: _invite, rev: 2),
      ),
    );
    expect(again.events, isEmpty, reason: 'sender sees it before its ok');

    final done = reduce(
      again.state,
      const ServerEventAction(
        'invite.updated',
        wire.InviteUpdatedEvent(
          inviteId: 'i1',
          status: wire.InviteStatus.accepted,
          by: 'host',
          rev: 3,
        ),
      ),
    );
    expect(done.state.invites, isEmpty);
    final update = done.events.single as InviteUpdated;
    expect((update.status, update.by), (LiveInviteStatus.accepted, 'host'));
  });

  test('our own role change updates role and capabilities', () {
    final r = reduce(
      _joined(),
      const ServerEventAction(
        'role.changed',
        wire.RoleChangedEvent(
          userId: 'me',
          role: wire.Role.cohost,
          caps: ['subscribe', 'publish:video', 'publish:audio'],
          by: 'server',
          rev: 4,
        ),
      ),
    );
    expect(r.state.participants['me']!.role, LiveRole.cohost);
    expect(r.state.capabilities, contains('publish:video'));
    expect((r.events.single as RoleChanged).participant.id, 'me');
  });
}
