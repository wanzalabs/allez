import 'package:flutter_test/flutter_test.dart';
import 'package:live_class/session/coach_actions.dart';

import 'fake_class.dart';
import 'package:live_class/session/stage.dart';

void main() {
  test('a rest moves everyone to the next set, and can end early', () async {
    final made = await FakeClass.open();
    final session = made.session;
    await session.countRep();
    expect(session.coachRep.value, 1);

    await session.startRest(const Duration(seconds: 60));
    await until(() => session.workout.set == 2);
    expect(session.coachRep.value, 0, reason: 'a new set starts from 0');

    await session.endRest();
    await until(() => session.workout.restEndsAt == null);
    expect(session.workout.set, 2);
    final writes = made.server.of('state.set').map(FakeServer.payload);
    expect(
      writes.map((d) => d['if_rev']),
      [0, 5],
      reason: 'the server refuses a write that names no revision',
    );
    session.dispose();
  });

  test(
    'my reps are sent with their set, and start again in the next',
    () async {
      final made = await FakeClass.open(coach: false);
      final session = made.session;
      await session.addRep();
      await session.addRep();
      expect(session.repsOf('me'), 2);

      await session.startRest(const Duration(seconds: 60));
      await until(() => session.workout.set == 2);
      expect(session.repsOf('me'), 0);
      session.dispose();
    },
  );

  test('the coach is not one of the members', () async {
    final made = await FakeClass.open(others: ['Thomas', 'Sarah']);
    expect(made.session.isCoach, isTrue);
    expect(made.session.members.map((m) => m.name), ['Thomas', 'Sarah']);
    made.session.dispose();
  });

  test('the coach mutes, and then asks to unmute', () async {
    final made = await FakeClass.open(others: ['Sarah']);
    final session = made.session;
    final said = <String>[];
    session.notices.listen(said.add);
    final sarah = session.members.single;
    expect(session.allMuted, isTrue);

    await session.toggleAllMuted();
    await session.toggleMuted(sarah);
    expect(made.server.of('media.ask_unmute').map(FakeServer.payload), [
      {'kind': 'audio'},
      {'kind': 'audio', 'user_id': 'Sarah'},
    ]);

    made.publish('Sarah', source: 'microphone');
    await until(() => !session.isMuted('Sarah'));
    await session.toggleMuted(sarah);
    await session.toggleAllMuted();
    expect(made.server.of('media.mute'), hasLength(1));
    expect(made.server.of('media.mute_all'), hasLength(1));
    await until(() => said.length == 4);
    expect(said, [
      'Asked everyone to unmute',
      'Asked Sarah to unmute',
      'Sarah is muted',
      'Everyone is muted',
    ]);
    session.dispose();
  });

  test('being asked to unmute waits for an answer', () async {
    final made = await FakeClass.open(coach: false);
    final session = made.session;
    made.server.conns.last.send(
      '{"v":0,"t":"test.ask","ts":1,"d":{"by":"Darren"}}',
    );
    await until(() => session.askedToUnmute != null);
    expect(session.askedToUnmute, 'Darren');
    expect(session.microphoneOn, isFalse);
    session.dispose();
  });

  test('the coach is the host on air, not one who only looks on', () async {
    final made = await FakeClass.open(coach: false, hosts: ['Studio', 'Nati']);
    final session = made.session;
    made.publish('Nati', source: 'camera');
    await until(() => session.cameraOf('Nati') != null);
    expect(session.coach?.name, 'Nati');
    session.dispose();
  });

  test('the backend names people who left, and is asked once', () async {
    final made = await FakeClass.open();
    final session = made.session;
    expect(session.nameOf('gone'), '…');
    session.nameOf('gone');
    await until(() => session.nameOf('gone') == 'Aoife B.');
    session.nameOf('unknown');
    await until(() => session.nameOf('unknown') == 'Someone who left');
    expect(made.backend.asked, ['gone', 'unknown']);
    session.dispose();
  });
}
