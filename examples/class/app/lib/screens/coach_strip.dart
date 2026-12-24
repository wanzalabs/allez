import 'package:flutter/material.dart';
import 'package:live_class/screens/coach_tile.dart';
import 'package:live_class/session/class_session.dart';
import 'package:allez/allez.dart';

/// The coach's grid while one thing is large: whoever is in the spotlight, or
/// a shared screen. The [others] are in a strip, below or at the side.
class CoachStrip extends StatelessWidget {
  const CoachStrip({
    required this.session,
    required this.large,
    required this.others,
    required this.bottom,
    required this.onTap,
    super.key,
  });

  static const _gap = 8.0;

  final ClassSession session;
  final Widget large;
  final List<LiveParticipant> others;

  /// Room below, for what floats over it.
  final double bottom;
  final VoidCallback onTap;

  Widget _tile(LiveParticipant p) =>
      CoachTile(key: ValueKey(p.id), session: session, person: p, onTap: onTap);

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final lies = box.maxWidth > box.maxHeight;
      final strip = lies ? 128.0 : (box.maxHeight * .28).clamp(84.0, 140.0);
      return Padding(
        padding: EdgeInsets.only(bottom: bottom),
        child: Flex(
          direction: lies ? Axis.horizontal : Axis.vertical,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: _gap,
          children: [
            Expanded(child: large),
            if (others.isNotEmpty)
              SizedBox(
                width: lies ? strip : null,
                height: lies ? null : strip,
                child: ListView.separated(
                  scrollDirection: lies ? Axis.vertical : Axis.horizontal,
                  padding: EdgeInsets.zero,
                  itemCount: others.length,
                  separatorBuilder: (_, _) =>
                      const SizedBox(width: _gap, height: _gap),
                  itemBuilder: (_, i) => SizedBox(
                    width: lies ? null : 112,
                    height: lies ? 96 : null,
                    child: _tile(others[i]),
                  ),
                ),
              ),
          ],
        ),
      );
    },
  );
}
