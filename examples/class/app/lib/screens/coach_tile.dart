import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/person_video.dart';
import 'package:live_class/ui/reps.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// One person, as the coach sees them.
class CoachTile extends StatelessWidget {
  const CoachTile({
    required this.session,
    required this.person,
    required this.onTap,
    super.key,
  });

  final ClassSession session;
  final LiveParticipant person;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final target = session.workout.target;
    final reps = session.repsOf(person.id);
    final done = reps >= target;
    final muted = session.isMuted(person.id);
    final training = person.role == LiveRole.cohost;
    final spotlit = session.spotlit?.id == person.id;
    return Tap(
      label:
          '${person.name}, ${switch (person.role) {
            LiveRole.cohost => '$reps of $target reps',
            LiveRole.host => 'host',
            _ => 'watching only',
          }}'
          '${muted ? ', muted' : ''}${spotlit ? ', in the spotlight' : ''}',
      onTap: onTap,
      child: Container(
        foregroundDecoration: done
            ? BoxDecoration(
                borderRadius: BorderRadius.circular(14),
                border: Border.all(color: Palette.green, width: 2),
              )
            : null,
        child: ClipRRect(
          borderRadius: BorderRadius.circular(14),
          child: Stack(
            fit: StackFit.expand,
            children: [
              const ColoredBox(color: Color(0xFF18181B)),
              WholeVideo(session: session, person: person),
              Positioned(
                left: 5,
                top: 5,
                child: training
                    ? RepBadge(reps: reps, target: target)
                    : _Badge(
                        person.role == LiveRole.host ? 'Host' : 'Watching',
                        color: const Color(0x9E000000),
                        text: Palette.text,
                      ),
              ),
              Positioned(
                right: 6,
                top: 6,
                child: Row(
                  spacing: 4,
                  children: [
                    if (spotlit)
                      const _Badge(
                        'Spotlight',
                        color: Palette.text,
                        text: Palette.background,
                      ),
                    if (done)
                      const _Badge(
                        'Set done',
                        color: Palette.green,
                        text: Palette.background,
                      ),
                  ],
                ),
              ),
              Align(
                alignment: Alignment.bottomCenter,
                child: Container(
                  height: 28,
                  padding: const EdgeInsets.symmetric(horizontal: 8),
                  decoration: const BoxDecoration(
                    gradient: LinearGradient(
                      begin: Alignment.topCenter,
                      end: Alignment.bottomCenter,
                      colors: [Color(0x00000000), Color(0xBF000000)],
                    ),
                  ),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          person.name,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: font(12, weight: FontWeight.w600),
                        ),
                      ),
                      AppIcon(
                        muted ? AppIcons.micOff : AppIcons.mic,
                        size: 14,
                        color: muted ? Palette.redText : Palette.green,
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// A shared screen, as the coach sees it.
class ScreenTile extends StatelessWidget {
  const ScreenTile({required this.session, required this.track, super.key});

  final ClassSession session;
  final LiveTrack track;

  @override
  Widget build(BuildContext context) => Semantics(
    label: '${session.nameOf(track.ownerId)} shares a screen',
    child: ClipRRect(
      borderRadius: BorderRadius.circular(14),
      child: Stack(
        fit: StackFit.expand,
        children: [
          SharedScreen(session: session, track: track),
          Positioned(
            right: 6,
            top: 6,
            child: _Badge(
              'Screen · ${session.nameOf(track.ownerId)}',
              color: Palette.text,
              text: Palette.background,
            ),
          ),
        ],
      ),
    ),
  );
}

class _Badge extends StatelessWidget {
  const _Badge(this.label, {required this.color, required this.text});

  final String label;
  final Color color;
  final Color text;

  @override
  Widget build(BuildContext context) => Container(
    height: 18,
    padding: const EdgeInsets.symmetric(horizontal: 6),
    alignment: Alignment.center,
    decoration: BoxDecoration(
      color: color,
      borderRadius: BorderRadius.circular(6),
    ),
    child: Text(
      label,
      style: font(10, weight: FontWeight.w700, color: text, height: 1),
    ),
  );
}
