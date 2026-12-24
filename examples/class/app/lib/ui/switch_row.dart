import 'package:flutter/material.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';

/// Something to switch on and off, with an icon and a name.
class SwitchRow extends StatelessWidget {
  const SwitchRow({
    required this.icon,
    required this.iconColor,
    required this.label,
    required this.on,
    required this.onTap,
    this.height = 38,
    super.key,
  });

  final AppIcons icon;
  final Color iconColor;
  final String label;
  final bool on;
  final VoidCallback onTap;
  final double height;

  @override
  Widget build(BuildContext context) => Semantics(
    toggled: on,
    label: label,
    excludeSemantics: true,
    onTap: onTap,
    child: GestureDetector(
      onTap: onTap,
      child: Container(
        height: height,
        padding: const EdgeInsets.symmetric(horizontal: 10),
        decoration: BoxDecoration(
          color: Palette.field,
          borderRadius: BorderRadius.circular(10),
          border: Border.all(color: Palette.line),
        ),
        child: Row(
          spacing: 8,
          children: [
            AppIcon(icon, color: iconColor),
            Expanded(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: font(13, weight: FontWeight.w500),
              ),
            ),
            AnimatedContainer(
              duration: const Duration(milliseconds: 150),
              width: 34,
              height: 20,
              padding: const EdgeInsets.all(2),
              alignment: on ? Alignment.centerRight : Alignment.centerLeft,
              decoration: BoxDecoration(
                color: on ? Palette.red : const Color(0xFF3A3A40),
                borderRadius: BorderRadius.circular(999),
              ),
              child: const SizedBox.square(
                dimension: 16,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: Colors.white,
                    shape: BoxShape.circle,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    ),
  );
}

/// The red line and the name of the class, on top of a sheet.
class ClassTitle extends StatelessWidget {
  const ClassTitle(this.line, this.title, {super.key});

  final String line;
  final String title;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    spacing: 4,
    children: [
      Text(
        line.toUpperCase(),
        style: font(
          11,
          weight: FontWeight.w700,
          color: Palette.redText,
          spacing: 1.1,
        ),
      ),
      Text(title, style: font(22, weight: FontWeight.w700)),
    ],
  );
}
