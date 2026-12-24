import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// How messages look.
enum ChatStyle {
  /// Over the video, with avatars.
  overlay,

  /// In the panel beside the video.
  panel,

  /// For the coach: every message has "Reply".
  coach,

  /// The same, smaller.
  coachSmall,
}

/// The messages, newest at the bottom. Scrolls, and takes only the room it
/// needs.
class ChatMessages extends StatelessWidget {
  const ChatMessages({
    required this.session,
    required this.style,
    this.onReply,
    super.key,
  });

  final ClassSession session;
  final ChatStyle style;
  final ValueChanged<LiveChatMessage>? onReply;

  @override
  Widget build(BuildContext context) {
    final messages = session.state.chat;
    final list = ListView.separated(
      reverse: true,
      shrinkWrap: true,
      padding: EdgeInsets.zero,
      itemCount: messages.length,
      separatorBuilder: (_, _) =>
          SizedBox(height: style.index < ChatStyle.coach.index ? 8 : 6),
      itemBuilder: (_, i) {
        final message = messages[messages.length - 1 - i];
        final coach = message.from == session.coach?.id;
        final name = session.nameOf(message.from);
        return switch (style) {
          ChatStyle.overlay => _OverlayMessage(
            message.text,
            name,
            coach: coach,
          ),
          ChatStyle.panel => _PanelMessage(message.text, name, coach: coach),
          ChatStyle.coach || ChatStyle.coachSmall => _CoachMessage(
            message.text,
            name,
            small: style == ChatStyle.coachSmall,
            onReply: coach ? null : () => onReply?.call(message),
          ),
        };
      },
    );
    if (style != ChatStyle.overlay) return list;
    // Messages fade out at the top instead of ending in a hard line.
    return ShaderMask(
      blendMode: BlendMode.dstIn,
      shaderCallback: (box) => const LinearGradient(
        begin: Alignment.topCenter,
        end: Alignment.bottomCenter,
        colors: [Color(0x00FFFFFF), Color(0xFFFFFFFF)],
        stops: [0, .08],
      ).createShader(box),
      child: list,
    );
  }
}

const _coachBox = BoxDecoration(
  color: Color(0x29E0242A),
  borderRadius: BorderRadius.all(Radius.circular(12)),
  border: Border.fromBorderSide(BorderSide(color: Color(0x73E0242A))),
);

class _CoachBadge extends WidgetSpan {
  _CoachBadge()
    : super(
        alignment: PlaceholderAlignment.middle,
        child: Container(
          margin: const EdgeInsets.only(left: 4),
          padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
          decoration: BoxDecoration(
            color: Palette.red,
            borderRadius: BorderRadius.circular(4),
          ),
          child: Text('COACH', style: font(9, weight: FontWeight.w700)),
        ),
      );
}

/// Keeps white text readable on a bright video.
const _shadows = [
  Shadow(color: Color(0xB3000000), blurRadius: 3, offset: Offset(0, 1)),
  Shadow(color: Color(0x80000000), blurRadius: 8),
];

class _OverlayMessage extends StatelessWidget {
  const _OverlayMessage(this.text, this.name, {required this.coach});

  final String text;
  final String name;
  final bool coach;

  @override
  Widget build(BuildContext context) => Container(
    decoration: coach ? _coachBox : null,
    padding: coach ? const EdgeInsets.all(8) : null,
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: 8,
      children: [
        Avatar(name, size: 26, coach: coach),
        Expanded(
          child: Text.rich(
            TextSpan(
              style: font(13, height: 1.35).copyWith(shadows: _shadows),
              children: [
                TextSpan(
                  text: coach ? 'Coach $name' : name,
                  style: font(
                    13,
                    weight: FontWeight.w600,
                    color: coach ? Palette.text : Palette.soft,
                  ),
                ),
                if (coach) _CoachBadge(),
                TextSpan(text: '\n$text'),
              ],
            ),
          ),
        ),
      ],
    ),
  );
}

class _PanelMessage extends StatelessWidget {
  const _PanelMessage(this.text, this.name, {required this.coach});

  final String text;
  final String name;
  final bool coach;

  @override
  Widget build(BuildContext context) => Container(
    decoration: coach ? _coachBox : null,
    padding: coach
        ? const EdgeInsets.symmetric(horizontal: 8, vertical: 7)
        : null,
    child: Text.rich(
      TextSpan(
        style: font(
          12,
          height: 1.35,
          color: coach ? Palette.text : const Color(0xFFD4D4D8),
        ),
        children: [
          TextSpan(
            text: coach ? 'Coach $name' : name,
            style: font(
              12,
              weight: coach ? FontWeight.w700 : FontWeight.w600,
              color: coach ? Palette.text : Palette.muted,
            ),
          ),
          if (coach) _CoachBadge(),
          TextSpan(text: coach ? '\n$text' : '  $text'),
        ],
      ),
    ),
  );
}

class _CoachMessage extends StatelessWidget {
  const _CoachMessage(
    this.text,
    this.name, {
    required this.small,
    this.onReply,
  });

  final String text;
  final String name;
  final bool small;

  /// Null for the coach's own messages.
  final VoidCallback? onReply;

  @override
  Widget build(BuildContext context) {
    final size = small ? 11.0 : 12.0;
    final who = Text(
      onReply == null ? 'You' : name,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: font(
        size,
        weight: FontWeight.w700,
        color: const Color(0xFFD4D4D8),
      ),
    );
    return Container(
      padding: EdgeInsets.symmetric(
        horizontal: small ? 7 : 9,
        vertical: small ? 5 : 7,
      ),
      decoration: BoxDecoration(
        color: Palette.bubble,
        borderRadius: BorderRadius.circular(small ? 8 : 10),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(child: who),
              if (onReply != null)
                Tap(
                  label: 'Reply to $name',
                  onTap: onReply,
                  child: Padding(
                    padding: const EdgeInsets.only(left: 12),
                    child: Text(
                      'Reply',
                      style: font(
                        small ? 10 : 11,
                        weight: FontWeight.w700,
                        color: Palette.redText,
                      ),
                    ),
                  ),
                ),
            ],
          ),
          Text(text, style: font(size, height: 1.35)),
        ],
      ),
    );
  }
}
