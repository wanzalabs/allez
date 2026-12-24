import 'package:flutter/foundation.dart';

/// What the class is doing. It is in the room's shared state, so everyone
/// has the same, also people who join late.
@immutable
class Workout {
  const Workout({
    this.set = 1,
    this.sets = 5,
    this.target = 12,
    this.restEndsAt,
  });

  factory Workout.fromJson(Object? json) {
    if (json is! Map) return const Workout();
    final rest = json['rest_ends_at'];
    return Workout(
      set: json['set'] as int? ?? 1,
      sets: json['sets'] as int? ?? 5,
      target: json['target'] as int? ?? 12,
      restEndsAt: rest is int
          ? DateTime.fromMillisecondsSinceEpoch(rest)
          : null,
    );
  }

  /// The key in the shared state.
  static const key = 'workout';

  /// The current set, from 1.
  final int set;

  /// How many sets there are.
  final int sets;

  /// How many reps a set has.
  final int target;

  /// When the rest ends, on the server's clock.
  final DateTime? restEndsAt;

  Map<String, Object?> toJson() => {
    'set': set,
    'sets': sets,
    'target': target,
    'rest_ends_at': ?restEndsAt?.millisecondsSinceEpoch,
  };

  /// How long the rest still is at [now]; null when there is none.
  Duration? restAt(DateTime now) {
    final left = restEndsAt?.difference(now);
    return left == null || left <= Duration.zero ? null : left;
  }

  /// Rest for [length], then the next set.
  Workout rest(Duration length, DateTime now) => Workout(
    set: set < sets ? set + 1 : set,
    sets: sets,
    target: target,
    restEndsAt: now.add(length),
  );

  /// The same set, without a rest.
  Workout withoutRest() => Workout(set: set, sets: sets, target: target);

  @override
  bool operator ==(Object other) =>
      other is Workout &&
      other.set == set &&
      other.sets == sets &&
      other.target == target &&
      other.restEndsAt == restEndsAt;

  @override
  int get hashCode => Object.hash(set, sets, target, restEndsAt);
}
