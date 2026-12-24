import 'package:flutter/material.dart';

/// Shows how many video frames have been decoded (proves media flows).
class FramesBadge extends StatelessWidget {
  /// Creates the badge.
  const FramesBadge(this.frames, {super.key});

  /// Frames decoded so far.
  final int frames;

  @override
  Widget build(BuildContext context) => Positioned(
    left: 8,
    top: 8,
    child: DecoratedBox(
      decoration: BoxDecoration(
        color: Colors.black54,
        borderRadius: BorderRadius.circular(6),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        child: Text(
          'frames decoded: $frames',
          key: const Key('frames'),
          style: const TextStyle(color: Colors.white),
        ),
      ),
    ),
  );
}
