import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';

/// The member's own reps. A tap adds one.
class MyReps extends StatelessWidget {
  const MyReps(this.session, {this.compact = false, super.key});

  final ClassSession session;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final workout = session.workout;
    final reps = session.repsOf(session.state.selfId ?? '');
    return Tap(
      label: '$reps of ${workout.target} reps. Add one',
      onTap: session.addRep,
      child: Glass(
        radius: compact ? 12 : 14,
        padding: compact
            ? const EdgeInsets.symmetric(horizontal: 6, vertical: 8)
            : const EdgeInsets.symmetric(horizontal: 8, vertical: 10),
        child: Column(
          spacing: compact ? 2 : 4,
          children: [
            AppIcon(
              AppIcons.plus,
              size: compact ? 16 : 18,
              color: Palette.redText,
            ),
            Text(
              '$reps',
              style: font(
                compact ? 20 : 24,
                weight: FontWeight.w700,
                height: 1,
                num: true,
              ),
            ),
            if (!compact)
              Text(
                'of ${workout.target} reps',
                style: font(10, color: Palette.soft),
              ),
            _Sets(set: workout.set, sets: workout.sets, thick: compact ? 3 : 4),
            Text(
              'Set ${workout.set}',
              style: font(10, weight: FontWeight.w600, color: Palette.green),
            ),
          ],
        ),
      ),
    );
  }
}

/// One bar for each set; the current one is thicker.
class _Sets extends StatelessWidget {
  const _Sets({required this.set, required this.sets, required this.thick});

  final int set;
  final int sets;
  final double thick;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(top: 4),
    child: Row(
      spacing: 2,
      children: [
        for (var i = 1; i <= sets; i++)
          Expanded(
            child: Container(
              height: i == set ? thick + 2 : thick,
              decoration: BoxDecoration(
                color: i <= set ? Palette.green : const Color(0x4D4ADE80),
                borderRadius: BorderRadius.circular(2),
              ),
            ),
          ),
      ],
    ),
  );
}

/// What the coach is at: the rep, or how long the rest still is.
class CoachCount extends StatelessWidget {
  const CoachCount(this.session, {this.compact = false, super.key});

  final ClassSession session;
  final bool compact;

  @override
  Widget build(BuildContext context) => Every(
    const Duration(milliseconds: 200),
    builder: (context) {
      final rest = session.rest;
      return ValueListenableBuilder(
        valueListenable: session.coachRep,
        builder: (context, rep, _) {
          final icon = AppIcon(
            rest == null ? AppIcons.reps : AppIcons.timer,
            size: compact ? 14 : 18,
            color: Palette.amber,
          );
          final number = Text(
            rest == null ? '$rep' : restText(rest),
            style: font(
              compact ? 15 : 20,
              weight: FontWeight.w700,
              height: 1.1,
              num: true,
            ),
          );
          return Semantics(
            label: rest == null
                ? 'The coach is at rep $rep'
                : 'Rest, ${rest.inSeconds + 1} seconds left',
            excludeSemantics: true,
            child: Glass(
              radius: compact ? 12 : 14,
              padding: compact
                  ? const EdgeInsets.all(6)
                  : const EdgeInsets.symmetric(horizontal: 8, vertical: 10),
              child: compact
                  ? Row(
                      mainAxisAlignment: MainAxisAlignment.center,
                      spacing: 5,
                      children: [icon, number],
                    )
                  : Column(
                      spacing: 2,
                      children: [
                        icon,
                        number,
                        Text(
                          rest == null ? 'coach' : 'rest',
                          style: font(10, color: Palette.soft),
                        ),
                      ],
                    ),
            ),
          );
        },
      );
    },
  );
}

/// A rest is over when its last second has passed, so it is rounded up.
String restText(Duration rest) =>
    clock(Duration(seconds: (rest.inMilliseconds / 1000).ceil()));

/// Someone's reps, on their video.
class RepBadge extends StatelessWidget {
  const RepBadge({
    required this.reps,
    required this.target,
    this.small = false,
    super.key,
  });

  final int reps;
  final int target;
  final bool small;

  @override
  Widget build(BuildContext context) {
    final color = reps >= target ? Palette.green : Palette.text;
    return Semantics(
      label: '$reps of $target reps',
      excludeSemantics: true,
      child: Container(
        height: small ? 15 : 18,
        padding: EdgeInsets.symmetric(horizontal: small ? 4 : 6),
        decoration: BoxDecoration(
          color: const Color(0x9E000000),
          borderRadius: BorderRadius.circular(small ? 5 : 6),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          spacing: small ? 2 : 3,
          children: [
            AppIcon(AppIcons.reps, size: small ? 8 : 11, color: color),
            Text(
              small ? '$reps' : '$reps/$target',
              style: font(
                small ? 9 : 11,
                weight: FontWeight.w700,
                color: color,
                height: 1,
                num: true,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
