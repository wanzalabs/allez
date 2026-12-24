import 'package:flutter/material.dart';
import 'package:live_class/session/devices.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// Opens a panel: from the bottom on an upright phone, in the middle of one
/// that lies.
Future<T?> showPanel<T>(BuildContext context, WidgetBuilder builder) {
  if (MediaQuery.orientationOf(context) == Orientation.landscape) {
    return showDialog<T>(
      context: context,
      barrierColor: const Color(0x99000000),
      builder: (context) => Center(
        child: Material(
          type: MaterialType.transparency,
          child: Container(
            width: 360,
            margin: const EdgeInsets.all(12),
            padding: const EdgeInsets.all(18),
            decoration: BoxDecoration(
              color: Palette.sheet,
              borderRadius: BorderRadius.circular(20),
              border: Border.all(color: const Color(0x1AFFFFFF)),
            ),
            child: SingleChildScrollView(child: builder(context)),
          ),
        ),
      ),
    );
  }
  return showModalBottomSheet<T>(
    context: context,
    isScrollControlled: true,
    backgroundColor: Colors.transparent,
    barrierColor: const Color(0x8C000000),
    builder: (context) => SheetFrame(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(20, 10, 20, 12),
        child: SingleChildScrollView(child: builder(context)),
      ),
    ),
  );
}

/// The shape of a sheet at the bottom of the screen.
class SheetFrame extends StatelessWidget {
  const SheetFrame({required this.child, super.key});

  final Widget child;

  @override
  Widget build(BuildContext context) => Container(
    decoration: const BoxDecoration(
      color: Palette.sheet,
      borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      border: Border(top: BorderSide(color: Palette.line)),
    ),
    child: SafeArea(
      top: false,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Center(
            child: Container(
              width: 40,
              height: 4,
              margin: const EdgeInsets.only(top: 10),
              decoration: BoxDecoration(
                color: const Color(0x40FFFFFF),
                borderRadius: BorderRadius.circular(2),
              ),
            ),
          ),
          Flexible(child: child),
        ],
      ),
    ),
  );
}

/// A question with answers below it.
class Question extends StatelessWidget {
  const Question({
    required this.title,
    required this.text,
    required this.answers,
    super.key,
  });

  final String title;
  final String text;
  final List<Widget> answers;

  @override
  Widget build(BuildContext context) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    spacing: 10,
    children: [
      Text(title, style: font(18, weight: FontWeight.w700)),
      Text(text, style: font(13, color: Palette.muted, height: 1.45)),
      const SizedBox.shrink(),
      ...answers,
    ],
  );
}

/// A quiet answer to a [Question], such as "Cancel".
class QuietButton extends StatelessWidget {
  const QuietButton(this.label, {required this.onTap, super.key});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Tap(
    label: label,
    onTap: onTap,
    child: SizedBox(
      height: 44,
      child: Center(
        child: Text(
          label,
          style: font(14, weight: FontWeight.w600, color: Palette.soft),
        ),
      ),
    ),
  );
}

/// Asks before something that can't be undone.
Future<bool> confirm(
  BuildContext context, {
  required String title,
  required String text,
  required String yes,
}) async =>
    await showPanel<bool>(
      context,
      (context) => Question(
        title: title,
        text: text,
        answers: [
          BigButton(label: yes, onTap: () => Navigator.pop(context, true)),
          QuietButton('Cancel', onTap: () => Navigator.pop(context, false)),
        ],
      ),
    ) ??
    false;

/// What a member can choose when they leave.
enum LeaveChoice { watch, leave }

Future<LeaveChoice?> askLeave(BuildContext context, {required bool training}) =>
    showPanel<LeaveChoice>(
      context,
      (context) => Question(
        title: 'Leave the class?',
        text: training
            ? 'You can keep watching the coach with your camera and mic off, '
                  'or leave the session completely.'
            : 'You can come back while the class is live.',
        answers: [
          if (training)
            _WatchOnly(onTap: () => Navigator.pop(context, LeaveChoice.watch)),
          BigButton(
            label: 'Leave session',
            height: 52,
            leading: const AppIcon(AppIcons.leave),
            onTap: () => Navigator.pop(context, LeaveChoice.leave),
          ),
          QuietButton('Cancel', onTap: () => Navigator.pop(context)),
        ],
      ),
    );

class _WatchOnly extends StatelessWidget {
  const _WatchOnly({required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Tap(
    label: 'Continue watching only',
    onTap: onTap,
    child: Container(
      constraints: const BoxConstraints(minHeight: 52),
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 6),
      decoration: BoxDecoration(
        color: Palette.field,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: const Color(0x1AFFFFFF)),
      ),
      child: Row(
        spacing: 12,
        children: [
          const AppIcon(AppIcons.eye),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Continue watching only',
                  style: font(14, weight: FontWeight.w600),
                ),
                Text(
                  'Camera and mic off, chat stays on',
                  style: font(12, color: Palette.muted),
                ),
              ],
            ),
          ),
        ],
      ),
    ),
  );
}

/// Lets the person pick a camera; null if they didn't.
Future<LiveCamera?> pickCamera(BuildContext context, Devices devices) =>
    _pick(context, 'Camera', devices.cameras, devices.camera, devices.nameOf);

/// Lets the person pick a microphone; null if they didn't.
Future<LiveMicrophone?> pickMicrophone(BuildContext context, Devices devices) =>
    _pick(
      context,
      'Microphone',
      devices.microphones,
      devices.microphone,
      (m) => m.label,
    );

Future<T?> _pick<T>(
  BuildContext context,
  String title,
  List<T> all,
  T? chosen,
  String Function(T) nameOf,
) => showPanel<T>(
  context,
  (context) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    spacing: 8,
    children: [
      Padding(
        padding: const EdgeInsets.only(bottom: 4),
        child: Text(title, style: font(18, weight: FontWeight.w700)),
      ),
      if (all.isEmpty)
        Text('None found', style: font(13, color: Palette.muted)),
      for (final one in all)
        Tap(
          label: nameOf(one),
          onTap: () => Navigator.pop(context, one),
          child: Container(
            constraints: const BoxConstraints(minHeight: 48),
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
            decoration: BoxDecoration(
              color: Palette.field,
              borderRadius: BorderRadius.circular(12),
              border: Border.all(
                color: one == chosen ? Palette.red : Palette.line,
              ),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    nameOf(one),
                    style: font(14, weight: FontWeight.w600),
                  ),
                ),
                if (one == chosen)
                  const AppIcon(AppIcons.check, size: 16, color: Palette.green),
              ],
            ),
          ),
        ),
    ],
  ),
);
