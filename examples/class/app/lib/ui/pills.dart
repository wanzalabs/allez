import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';

/// The red pill with the time the class is live.
class LivePill extends StatelessWidget {
  const LivePill(this.session, {super.key});

  final ClassSession session;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
    decoration: BoxDecoration(
      color: Palette.red,
      borderRadius: BorderRadius.circular(999),
    ),
    child: Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 6,
      children: [
        const Dot(color: Palette.text, size: 6),
        Text('LIVE', style: font(12, weight: FontWeight.w700)),
        Every(
          const Duration(milliseconds: 500),
          builder: (_) => Text(
            clock(session.liveFor),
            style: font(12, weight: FontWeight.w700, num: true),
          ),
        ),
      ],
    ),
  );
}

class Dot extends StatelessWidget {
  const Dot({required this.color, required this.size, super.key});

  final Color color;
  final double size;

  @override
  Widget build(BuildContext context) => Container(
    width: size,
    height: size,
    decoration: BoxDecoration(color: color, shape: BoxShape.circle),
  );
}

/// How many members there are.
class CountPill extends StatelessWidget {
  const CountPill(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Glass(
    padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 6),
    child: Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 4,
      children: [
        const AppIcon(AppIcons.eye, size: 14),
        Text(text, style: font(12, weight: FontWeight.w600, num: true)),
      ],
    ),
  );
}

/// The class and its coach.
class CoachPill extends StatelessWidget {
  const CoachPill(this.session, {this.compact = false, super.key});

  final ClassSession session;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final coach = session.coach?.name ?? session.info.coach;
    return Glass(
      padding: const EdgeInsets.fromLTRB(4, 4, 12, 4),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 8,
        children: [
          Avatar(coach, size: compact ? 30 : 34, coach: true),
          Flexible(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  session.info.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: font(compact ? 12 : 13, weight: FontWeight.w600),
                ),
                Text(
                  'Coach $coach',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: font(compact ? 10 : 11, color: Palette.soft),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// A button with an icon, a text and an arrow down: the camera, the
/// microphone. Without [text] only the icon and the arrow.
class SourceButton extends StatelessWidget {
  const SourceButton({
    required this.icon,
    required this.label,
    required this.onTap,
    this.text,
    this.glass = false,
    this.on = true,
    this.height = 32,
    this.border = false,
    super.key,
  });

  final AppIcons icon;
  final String label;
  final String? text;
  final VoidCallback onTap;
  final bool glass;

  /// Green while the device is on.
  final bool on;
  final double height;
  final bool border;

  @override
  Widget build(BuildContext context) {
    final row = Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 6,
      children: [
        AppIcon(icon, size: 14, color: on ? Palette.green : Palette.soft),
        if (text case final text?)
          Flexible(
            fit: FlexFit.tight,
            child: Text(
              text,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: font(12, weight: FontWeight.w600),
            ),
          ),
        const AppIcon(AppIcons.down, size: 14, color: Palette.muted),
      ],
    );
    const padding = EdgeInsets.symmetric(horizontal: 10);
    return Tap(
      label: '$label. Change',
      onTap: onTap,
      child: glass
          ? Glass(
              height: height,
              radius: text == null ? 999 : 10,
              padding: padding,
              child: row,
            )
          : Container(
              height: height,
              padding: padding,
              decoration: BoxDecoration(
                color: border ? Palette.field : Palette.control,
                borderRadius: BorderRadius.circular(10),
                border: border ? Border.all(color: Palette.line) : null,
              ),
              child: row,
            ),
    );
  }
}
