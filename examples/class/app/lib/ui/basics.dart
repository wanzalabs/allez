import 'dart:async';
import 'dart:ui';

import 'package:flutter/material.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';

/// Something to tap, with a name for screen readers.
class Tap extends StatelessWidget {
  const Tap({
    required this.label,
    required this.onTap,
    required this.child,
    super.key,
  });

  final String label;
  final VoidCallback? onTap;
  final Widget child;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    enabled: onTap != null,
    label: label,
    excludeSemantics: true,
    onTap: onTap,
    child: GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: child,
    ),
  );
}

/// A dark pane that blurs the video behind it.
class Glass extends StatelessWidget {
  const Glass({
    required this.child,
    this.radius = 999,
    this.padding = EdgeInsets.zero,
    this.height,
    this.width,
    super.key,
  });

  final Widget child;
  final double radius;
  final EdgeInsets padding;
  final double? height;
  final double? width;

  @override
  Widget build(BuildContext context) => ClipRRect(
    borderRadius: BorderRadius.circular(radius),
    child: BackdropFilter(
      filter: ImageFilter.blur(sigmaX: 14, sigmaY: 14),
      child: Container(
        height: height,
        width: width,
        padding: padding,
        decoration: BoxDecoration(
          color: const Color(0x940C0C0E),
          borderRadius: BorderRadius.circular(radius),
          border: Border.all(color: const Color(0x17FFFFFF)),
        ),
        child: child,
      ),
    ),
  );
}

/// The round buttons: microphone, camera, chat.
class RoundButton extends StatelessWidget {
  const RoundButton({
    required this.icon,
    required this.label,
    required this.onTap,
    this.color = Palette.control,
    this.iconColor = Palette.text,
    this.size = 44,
    this.badge = 0,
    super.key,
  });

  final AppIcons icon;
  final String label;
  final VoidCallback? onTap;
  final Color color;
  final Color iconColor;
  final double size;
  final int badge;

  @override
  Widget build(BuildContext context) => Tap(
    label: badge > 0 ? '$label, $badge new messages' : label,
    onTap: onTap,
    child: Stack(
      clipBehavior: Clip.none,
      children: [
        Container(
          width: size,
          height: size,
          decoration: BoxDecoration(color: color, shape: BoxShape.circle),
          alignment: Alignment.center,
          child: AppIcon(icon, color: iconColor),
        ),
        if (badge > 0)
          Positioned(top: -3, right: -3, child: CountBadge(badge, size: 16)),
      ],
    ),
  );
}

/// A small red number.
class CountBadge extends StatelessWidget {
  const CountBadge(this.count, {this.size = 18, super.key});

  final int count;
  final double size;

  @override
  Widget build(BuildContext context) => Container(
    height: size,
    constraints: BoxConstraints(minWidth: size),
    padding: const EdgeInsets.symmetric(horizontal: 4),
    alignment: Alignment.center,
    decoration: BoxDecoration(
      color: Palette.red,
      borderRadius: BorderRadius.circular(999),
    ),
    child: Text(
      count > 99 ? '99+' : '$count',
      style: font(
        size == 16 ? 10 : 11,
        weight: FontWeight.w700,
        height: 1,
        num: true,
      ),
    ),
  );
}

/// The big buttons at the bottom of a sheet.
class BigButton extends StatelessWidget {
  const BigButton({
    required this.label,
    required this.onTap,
    this.leading,
    this.primary = true,
    this.busy = false,
    this.height = 50,
    super.key,
  });

  final String label;
  final VoidCallback? onTap;
  final Widget? leading;
  final bool primary;
  final bool busy;
  final double height;

  @override
  Widget build(BuildContext context) => Tap(
    label: label,
    onTap: busy ? null : onTap,
    child: Opacity(
      opacity: onTap == null && !busy ? 0.5 : 1,
      child: Container(
        height: height,
        padding: const EdgeInsets.symmetric(horizontal: 16),
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: primary ? Palette.red : Palette.field,
          borderRadius: BorderRadius.circular(14),
          border: primary ? null : Border.all(color: const Color(0x1AFFFFFF)),
        ),
        child: busy
            ? const SizedBox.square(
                dimension: 20,
                child: CircularProgressIndicator(
                  strokeWidth: 2,
                  color: Palette.text,
                ),
              )
            : Row(
                mainAxisSize: MainAxisSize.min,
                spacing: 8,
                children: [
                  ?leading,
                  Text(
                    label,
                    style: font(
                      primary ? 15 : 14,
                      weight: primary ? FontWeight.w700 : FontWeight.w600,
                    ),
                  ),
                ],
              ),
      ),
    ),
  );
}

/// Someone's initials in a circle.
class Avatar extends StatelessWidget {
  const Avatar(
    this.name, {
    required this.size,
    this.color,
    this.coach = false,
    super.key,
  });

  final String name;
  final double size;
  final Color? color;
  final bool coach;

  static const _colors = [
    Color(0xFF3B4A5C),
    Color(0xFF4A3B5C),
    Color(0xFF3B5C4A),
    Color(0xFF5C4A3B),
  ];

  static String initialsOf(String name) => name
      .split(RegExp(r'\s+'))
      .where((w) => w.isNotEmpty)
      .take(2)
      .map((w) => w.characters.first.toUpperCase())
      .join();

  @override
  Widget build(BuildContext context) => Container(
    width: size,
    height: size,
    alignment: Alignment.center,
    decoration: BoxDecoration(
      shape: BoxShape.circle,
      color: coach
          ? const Color(0xFF2A2D34)
          : color ?? _colors[name.hashCode.abs() % _colors.length],
      border: coach
          ? Border.all(color: Palette.red, width: size > 28 ? 2 : 1.5)
          : null,
    ),
    child: Text(
      initialsOf(name),
      style: font(size > 28 ? size * .34 : 10, weight: FontWeight.w700),
    ),
  );
}

/// Builds again [every] so often: for clocks and countdowns.
class Every extends StatefulWidget {
  const Every(this.every, {required this.builder, super.key});

  final Duration every;
  final WidgetBuilder builder;

  @override
  State<Every> createState() => _EveryState();
}

class _EveryState extends State<Every> {
  late final _timer = Timer.periodic(widget.every, (_) => setState(() {}));

  @override
  void initState() {
    super.initState();
    _timer;
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.builder(context);
}

/// `4:07`, or `1:04:07` from an hour on.
String clock(Duration d) {
  final time = d.isNegative ? Duration.zero : d;
  String two(int n) => n.toString().padLeft(2, '0');
  final minutes = time.inMinutes % 60;
  return time.inHours > 0
      ? '${time.inHours}:${two(minutes)}:${two(time.inSeconds % 60)}'
      : '$minutes:${two(time.inSeconds % 60)}';
}
