import 'package:flutter_test/flutter_test.dart';
import 'package:live_class/session/workout.dart';

void main() {
  final now = DateTime(2026, 1, 1, 18);
  const minute = Duration(minutes: 1);

  test('a class starts at set 1', () {
    expect(Workout.fromJson(null), const Workout());
    expect(Workout.fromJson('nonsense').set, 1);
  });

  test('a rest goes to the next set, and survives the trip as JSON', () {
    final resting = Workout.fromJson(
      const Workout().rest(minute, now).toJson(),
    );
    expect(resting.set, 2);
    expect(resting.restAt(now), minute);
    expect(resting.restAt(now.add(minute)), isNull);
  });

  test('ending the rest early keeps the set', () {
    final early = const Workout().rest(minute, now).withoutRest();
    expect((early.set, early.restAt(now)), (2, null));
  });

  test('there is no set after the last one', () {
    expect(const Workout(set: 5).rest(minute, now).set, 5);
  });
}
