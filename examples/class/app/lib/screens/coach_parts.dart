import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/coach_actions.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/reps.dart';
import 'package:live_class/ui/theme.dart';

/// How the class is doing, and the button to count with.
class ClassSummary extends StatelessWidget {
  const ClassSummary(this.session, {super.key});

  final ClassSession session;

  @override
  Widget build(BuildContext context) {
    final workout = session.workout;
    final done = session.trainees
        .where((m) => session.repsOf(m.id) >= workout.target)
        .length;
    return Row(
      spacing: 12,
      children: [
        _Number('Set', '${workout.set}/${workout.sets}'),
        _Number('Avg reps', '${session.averageReps}'),
        if (done > 0)
          Row(
            spacing: 4,
            children: [
              const AppIcon(AppIcons.check, size: 14, color: Palette.green),
              Text(
                '$done done',
                style: font(12, weight: FontWeight.w600, color: Palette.green),
              ),
            ],
          ),
        const Spacer(),
        CountButton(session),
      ],
    );
  }
}

class _Number extends StatelessWidget {
  const _Number(this.name, this.value);

  final String name;
  final String value;

  @override
  Widget build(BuildContext context) => Text.rich(
    TextSpan(
      text: '$name ',
      style: font(12, color: Palette.muted),
      children: [
        TextSpan(
          text: value,
          style: font(12, weight: FontWeight.w700, num: true),
        ),
      ],
    ),
  );
}

/// The coach taps this with every rep. During a rest it shows the time
/// that is left.
class CountButton extends StatelessWidget {
  const CountButton(this.session, {this.height = 32, super.key});

  final ClassSession session;
  final double height;

  @override
  Widget build(BuildContext context) => Every(
    const Duration(milliseconds: 200),
    builder: (context) {
      final rest = session.rest;
      return ValueListenableBuilder(
        valueListenable: session.coachRep,
        builder: (context, rep, _) => Tap(
          label: rest == null ? 'Rep $rep. Count one more' : 'End the rest',
          onTap: rest == null ? session.countRep : session.endRest,
          child: Container(
            height: height,
            padding: const EdgeInsets.symmetric(horizontal: 12),
            decoration: BoxDecoration(
              color: rest == null ? Palette.red : Palette.amber,
              borderRadius: BorderRadius.circular(999),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              spacing: 6,
              children: [
                AppIcon(
                  rest == null ? AppIcons.plus : AppIcons.timer,
                  size: 14,
                  color: rest == null ? Palette.text : Palette.background,
                ),
                Text(
                  rest == null ? 'Rep $rep' : 'Rest ${restText(rest)}',
                  style: font(
                    12,
                    weight: FontWeight.w700,
                    color: rest == null ? Palette.text : Palette.background,
                    num: true,
                  ),
                ),
              ],
            ),
          ),
        ),
      );
    },
  );
}

/// Short messages the coach sends with one tap. "Rest 60s" also starts the
/// timer for everyone.
class QuickReplies extends StatelessWidget {
  const QuickReplies(this.session, {this.small = false, super.key});

  final ClassSession session;
  final bool small;

  @override
  Widget build(BuildContext context) => Wrap(
    spacing: 6,
    runSpacing: 6,
    children: [
      for (final text in ['Great form', 'Slow it down'])
        _chip(text, () => session.send(text)),
      _chip('Rest 60s', () => session.startRest(const Duration(seconds: 60))),
    ],
  );

  Widget _chip(String text, VoidCallback onTap) => Tap(
    label: text,
    onTap: onTap,
    child: Container(
      height: small ? 24 : 28,
      padding: EdgeInsets.symmetric(horizontal: small ? 8 : 10),
      decoration: BoxDecoration(
        color: Palette.chip,
        borderRadius: BorderRadius.circular(999),
      ),
      child: Center(
        widthFactor: 1,
        child: Text(
          text,
          style: font(small ? 10 : 11, weight: FontWeight.w600),
        ),
      ),
    ),
  );
}

/// "End", outlined in red.
class EndButton extends StatelessWidget {
  const EndButton({required this.onTap, super.key});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Tap(
    label: 'End the class',
    onTap: onTap,
    child: Container(
      height: 36,
      padding: const EdgeInsets.symmetric(horizontal: 14),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: Palette.red, width: 1.5),
      ),
      child: Center(
        widthFactor: 1,
        child: Text(
          'End',
          style: font(13, weight: FontWeight.w700, color: Palette.redText),
        ),
      ),
    ),
  );
}

/// A small dark button in the coach's top row.
class TopButton extends StatelessWidget {
  const TopButton({
    required this.label,
    required this.onTap,
    required this.children,
    super.key,
  });

  final String label;
  final VoidCallback onTap;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Tap(
    label: label,
    onTap: onTap,
    child: Container(
      height: 32,
      constraints: const BoxConstraints(minWidth: 32),
      padding: const EdgeInsets.symmetric(horizontal: 9),
      decoration: BoxDecoration(
        color: Palette.control,
        borderRadius: BorderRadius.circular(10),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 6,
        children: children,
      ),
    ),
  );
}
