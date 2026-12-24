import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';

/// Dark edges, so white text on the video can be read.
class Shade extends StatelessWidget {
  const Shade({required this.top, required this.bottom, super.key});

  final double top;
  final double bottom;

  @override
  Widget build(BuildContext context) => IgnorePointer(
    child: Column(
      children: [
        _edge(top, Alignment.topCenter, Alignment.bottomCenter),
        const Spacer(),
        _edge(bottom, Alignment.bottomCenter, Alignment.topCenter),
      ],
    ),
  );

  Widget _edge(double height, Alignment from, Alignment to) => Container(
    height: height,
    decoration: BoxDecoration(
      gradient: LinearGradient(
        begin: from,
        end: to,
        colors: const [Color(0xBF000000), Color(0x00000000)],
      ),
    ),
  );
}

class Close extends StatelessWidget {
  const Close(this.onTap, {super.key});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Tap(
    label: 'Leave session',
    onTap: onTap,
    child: const Glass(
      width: 36,
      height: 36,
      child: Center(child: AppIcon(AppIcons.close)),
    ),
  );
}

/// What is large, when it isn't the coach.
class StageName extends StatelessWidget {
  const StageName(this.session, {super.key});

  final ClassSession session;

  @override
  Widget build(BuildContext context) {
    final String text;
    if (session.sharedScreen case final screen?) {
      text = 'Screen · ${session.nameOf(screen.ownerId)}';
    } else if (session.spotlit case final person?
        when person.id != session.coach?.id) {
      text = person.id == session.state.selfId
          ? "You're in the spotlight"
          : 'Spotlight · ${person.name}';
    } else {
      return const SizedBox.shrink();
    }
    return Center(
      child: Glass(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
        child: Text(
          text,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: font(12, weight: FontWeight.w600),
        ),
      ),
    );
  }
}

class WatchingOnly extends StatelessWidget {
  const WatchingOnly({super.key});

  @override
  Widget build(BuildContext context) => Center(
    child: Glass(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 6,
        children: [
          const AppIcon(AppIcons.eye, size: 14),
          Text('Watching only', style: font(12, weight: FontWeight.w600)),
          Flexible(
            child: Text(
              '· Chat on, camera and mic off',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: font(12, weight: FontWeight.w500, color: Palette.muted),
            ),
          ),
        ],
      ),
    ),
  );
}

class JoinButton extends StatelessWidget {
  const JoinButton({
    required this.joining,
    required this.onTap,
    this.height = 50,
    super.key,
  });

  final bool joining;
  final VoidCallback onTap;
  final double height;

  @override
  Widget build(BuildContext context) => BigButton(
    label: 'Join the class',
    height: height,
    busy: joining,
    leading: const AppIcon(AppIcons.camera),
    onTap: onTap,
  );
}
