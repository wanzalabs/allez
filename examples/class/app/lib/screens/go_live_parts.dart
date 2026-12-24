import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';

class NoCamera extends StatelessWidget {
  const NoCamera({super.key, required this.denied});

  final bool denied;

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: const Color(0xFF18181B),
    child: Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        spacing: 8,
        children: [
          const AppIcon(AppIcons.cameraOff, size: 28, color: Palette.muted),
          Text(
            denied
                ? "Allow the camera and microphone\nin your phone's settings."
                : 'Camera off',
            textAlign: TextAlign.center,
            style: font(13, color: Palette.muted, height: 1.4),
          ),
        ],
      ),
    ),
  );
}

class InputRow extends StatelessWidget {
  const InputRow({
    super.key,
    required this.icon,
    required this.title,
    required this.name,
    required this.onTap,
    this.level,
  });

  final AppIcons icon;
  final String title;
  final String name;
  final VoidCallback onTap;
  final ValueListenable<double>? level;

  @override
  Widget build(BuildContext context) => Tap(
    label: '$title: $name. Change',
    onTap: onTap,
    child: Container(
      height: 44,
      padding: const EdgeInsets.symmetric(horizontal: 12),
      decoration: BoxDecoration(
        color: Palette.field,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: Palette.line),
      ),
      child: Row(
        spacing: 10,
        children: [
          AppIcon(icon, color: Palette.soft),
          Expanded(
            child: Column(
              mainAxisAlignment: MainAxisAlignment.center,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  style: font(
                    11,
                    weight: FontWeight.w500,
                    color: Palette.muted,
                  ),
                ),
                Text(
                  name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: font(13, weight: FontWeight.w600),
                ),
              ],
            ),
          ),
          if (level case final level?)
            ValueListenableBuilder(
              valueListenable: level,
              builder: (_, v, _) => _Level(v),
            ),
          const AppIcon(AppIcons.down, size: 16, color: Palette.muted),
        ],
      ),
    ),
  );
}

/// How loud the microphone is, in four bars.
class _Level extends StatelessWidget {
  const _Level(this.level);

  /// From 0 to 1. Speech is mostly below 0.3.
  final double level;

  @override
  Widget build(BuildContext context) => Semantics(
    label: 'Input level',
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      spacing: 2,
      children: [
        for (final (height, from) in [
          (5.0, .01),
          (8.0, .05),
          (11.0, .12),
          (14.0, .25),
        ])
          Container(
            width: 3,
            height: height,
            decoration: BoxDecoration(
              color: level >= from ? Palette.green : const Color(0x33FFFFFF),
              borderRadius: BorderRadius.circular(1),
            ),
          ),
      ],
    ),
  );
}

class StreamOrientation extends StatelessWidget {
  const StreamOrientation({
    super.key,
    required this.landscape,
    required this.onChanged,
  });

  final bool landscape;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.all(3),
    decoration: BoxDecoration(
      color: Palette.row,
      borderRadius: BorderRadius.circular(12),
    ),
    child: Row(
      spacing: 4,
      children: [
        Expanded(child: _choice('Portrait', AppIcons.portrait, false)),
        Expanded(child: _choice('Landscape', AppIcons.landscape, true)),
      ],
    ),
  );

  Widget _choice(String name, AppIcons icon, bool value) {
    final chosen = value == landscape;
    final color = chosen ? Palette.text : Palette.muted;
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: chosen,
      child: Tap(
        label: name,
        onTap: () => onChanged(value),
        child: Container(
          height: 36,
          decoration: BoxDecoration(
            color: chosen ? Palette.avatar : null,
            borderRadius: BorderRadius.circular(9),
          ),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            spacing: 6,
            children: [
              AppIcon(icon, size: 15, color: color),
              Text(
                name,
                style: font(13, weight: FontWeight.w600, color: color),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
