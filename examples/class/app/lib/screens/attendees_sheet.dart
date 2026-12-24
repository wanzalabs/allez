import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/coach_actions.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/sheets.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// Everyone in the class, with what the coach can do for each.
Future<void> showAttendees(BuildContext context, ClassSession session) =>
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      barrierColor: const Color(0x8C000000),
      constraints: const BoxConstraints(maxWidth: 560),
      builder: (context) => SizedBox(
        height: (MediaQuery.sizeOf(context).height * .92).clamp(0, 600),
        child: SheetFrame(
          child: ListenableBuilder(
            listenable: session,
            builder: (context, _) => _Attendees(session),
          ),
        ),
      ),
    );

class _Attendees extends StatelessWidget {
  const _Attendees(this.session);

  final ClassSession session;

  @override
  Widget build(BuildContext context) {
    final allMuted = session.allMuted;
    final people = session.members
      ..sort((a, b) => session.repsOf(b.id).compareTo(session.repsOf(a.id)));
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
          child: Row(
            spacing: 8,
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text.rich(
                      TextSpan(
                        text: 'Attendees ',
                        style: font(18, weight: FontWeight.w700),
                        children: [
                          TextSpan(
                            text: '${people.length}',
                            style: font(
                              18,
                              weight: FontWeight.w700,
                              color: Palette.muted,
                            ),
                          ),
                        ],
                      ),
                    ),
                    Text(
                      'Sorted by reps',
                      style: font(12, color: Palette.muted),
                    ),
                  ],
                ),
              ),
              Tap(
                label: allMuted ? 'Ask all to unmute' : 'Mute all',
                onTap: session.toggleAllMuted,
                child: Container(
                  height: 36,
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  decoration: BoxDecoration(
                    color: Palette.chip,
                    borderRadius: BorderRadius.circular(999),
                  ),
                  child: Row(
                    spacing: 6,
                    children: [
                      AppIcon(
                        allMuted ? AppIcons.mic : AppIcons.muteAll,
                        size: 15,
                      ),
                      Text(
                        allMuted ? 'Ask to unmute' : 'Mute all',
                        style: font(12, weight: FontWeight.w600),
                      ),
                    ],
                  ),
                ),
              ),
              RoundButton(
                icon: AppIcons.close,
                label: 'Close members list',
                size: 36,
                color: Palette.chip,
                onTap: () => Navigator.pop(context),
              ),
            ],
          ),
        ),
        Expanded(
          child: ListView.separated(
            padding: const EdgeInsets.fromLTRB(12, 4, 12, 24),
            itemCount: people.length,
            separatorBuilder: (_, _) => const SizedBox(height: 6),
            itemBuilder: (_, i) => _Row(
              key: ValueKey(people[i].id),
              session: session,
              person: people[i],
            ),
          ),
        ),
      ],
    );
  }
}

class _Row extends StatelessWidget {
  const _Row({required this.session, required this.person, super.key});

  final ClassSession session;
  final LiveParticipant person;

  @override
  Widget build(BuildContext context) {
    final muted = session.isMuted(person.id);
    final training = person.role == LiveRole.cohost;
    final reps = session.repsOf(person.id);
    final done = reps >= session.workout.target;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
      decoration: BoxDecoration(
        color: Palette.row,
        borderRadius: BorderRadius.circular(14),
      ),
      child: Row(
        spacing: 10,
        children: [
          Avatar(person.name, size: 40, color: Palette.avatar),
          Expanded(
            child: Text(
              person.name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: font(14, weight: FontWeight.w600),
            ),
          ),
          if (training)
            Container(
              height: 20,
              padding: const EdgeInsets.symmetric(horizontal: 6),
              decoration: BoxDecoration(
                color: done ? Palette.green : Palette.avatar,
                borderRadius: BorderRadius.circular(6),
              ),
              child: Row(
                spacing: 3,
                children: [
                  AppIcon(
                    AppIcons.reps,
                    size: 11,
                    color: done ? Palette.background : Palette.text,
                  ),
                  Text(
                    '$reps',
                    style: font(
                      11,
                      weight: FontWeight.w700,
                      color: done ? Palette.background : Palette.text,
                      num: true,
                    ),
                  ),
                ],
              ),
            )
          else
            Text('Watching', style: font(12, color: Palette.muted)),
          _Square(
            icon: muted ? AppIcons.micOff : AppIcons.mic,
            color: muted ? Palette.redText : Palette.green,
            label: muted
                ? 'Ask ${person.name} to unmute'
                : 'Mute ${person.name}',
            onTap: training ? () => session.toggleMuted(person) : null,
          ),
          if (session.cameraOf(person.id) == null)
            _Square(
              icon: AppIcons.invite,
              label: 'Invite ${person.name} to turn on their camera',
              onTap: () => session.inviteCamera(person),
            ),
          _Square(
            icon: AppIcons.remove,
            color: Palette.redText,
            background: const Color(0x29E0242A),
            label: 'Remove ${person.name} from the live session',
            onTap: () async {
              final yes = await confirm(
                context,
                title: 'Remove ${person.name}?',
                text: "They leave now and can't come back for an hour.",
                yes: 'Remove',
              );
              if (yes) await session.remove(person);
            },
          ),
        ],
      ),
    );
  }
}

class _Square extends StatelessWidget {
  const _Square({
    required this.icon,
    required this.label,
    required this.onTap,
    this.color = Palette.text,
    this.background = Palette.chip,
  });

  final AppIcons icon;
  final String label;
  final VoidCallback? onTap;
  final Color color;
  final Color background;

  @override
  Widget build(BuildContext context) => Tap(
    label: label,
    onTap: onTap,
    child: Opacity(
      opacity: onTap == null ? .4 : 1,
      child: Container(
        width: 36,
        height: 36,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: background,
          borderRadius: BorderRadius.circular(10),
        ),
        child: AppIcon(icon, size: 15, color: color),
      ),
    ),
  );
}
