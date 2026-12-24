import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/person_video.dart';
import 'package:live_class/ui/reps.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// The others on camera, at the side of the large video.
class MemberRail extends StatefulWidget {
  const MemberRail(this.session, {this.compact = false, super.key});

  final ClassSession session;
  final bool compact;

  @override
  State<MemberRail> createState() => _MemberRailState();
}

class _MemberRailState extends State<MemberRail> {
  var _shown = true;

  @override
  Widget build(BuildContext context) {
    final session = widget.session;
    final self = session.state.selfId;
    final large = session.onStage?.id;
    // You come first, then the hosts who aren't the large one.
    final people = [
      ...session.trainees.where((p) => p.id == self),
      ?session.coach,
      ...session.hostsOnAir.where((h) => h.id != session.coach?.id),
      ...session.trainees.where((p) => p.id != self),
    ]..removeWhere((p) => p.id == large);
    if (people.isEmpty) return const SizedBox.shrink();
    final gap = widget.compact ? 6.0 : 8.0;
    final toggle = Tap(
      label: _shown ? 'Hide participants' : 'Show participants',
      onTap: () => setState(() => _shown = !_shown),
      child: Glass(
        height: widget.compact ? 28 : 30,
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          spacing: 4,
          children: [
            AppIcon(_shown ? AppIcons.eyeOff : AppIcons.people, size: 13),
            Text(
              _shown ? 'Hide' : '${people.length}',
              style: font(
                widget.compact ? 10 : 11,
                weight: _shown ? FontWeight.w600 : FontWeight.w700,
              ),
            ),
          ],
        ),
      ),
    );
    return SizedBox(
      width: widget.compact ? 58 : 68,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: gap,
        children: [
          if (_shown)
            Flexible(
              child: ListView.separated(
                shrinkWrap: true,
                padding: EdgeInsets.zero,
                itemCount: people.length,
                separatorBuilder: (_, _) => SizedBox(height: gap),
                itemBuilder: (_, i) => _Tile(
                  key: ValueKey(people[i].id),
                  session: session,
                  person: people[i],
                  compact: widget.compact,
                ),
              ),
            ),
          toggle,
        ],
      ),
    );
  }
}

class _Tile extends StatelessWidget {
  const _Tile({
    required this.session,
    required this.person,
    required this.compact,
    super.key,
  });

  final ClassSession session;
  final LiveParticipant person;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final me = person.id == session.state.selfId;
    final radius = BorderRadius.circular(compact ? 10 : 12);
    return Container(
      height: compact ? 74 : 90,
      foregroundDecoration: me
          ? BoxDecoration(
              borderRadius: radius,
              border: Border.all(color: Palette.red, width: 2),
            )
          : null,
      child: ClipRRect(
        borderRadius: radius,
        child: Stack(
          fit: StackFit.expand,
          children: [
            PersonVideo(
              session: session,
              person: person,
              avatarSize: 30,
              label: false,
            ),
            if (person.role == LiveRole.cohost)
              Positioned(
                left: 3,
                top: 3,
                child: RepBadge(
                  reps: session.repsOf(person.id),
                  target: session.workout.target,
                  small: true,
                ),
              ),
            Align(
              alignment: Alignment.bottomCenter,
              child: Container(
                color: const Color(0x8C000000),
                padding: EdgeInsets.symmetric(
                  horizontal: 5,
                  vertical: compact ? 2 : 3,
                ),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(
                        me ? 'You' : person.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: font(compact ? 9 : 10, weight: FontWeight.w600),
                      ),
                    ),
                    if (me && !session.microphoneOn)
                      const AppIcon(
                        AppIcons.micOff,
                        size: 12,
                        color: Palette.redText,
                      ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
