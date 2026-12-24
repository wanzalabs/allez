import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/chat.dart';
import 'package:live_class/ui/chat_messages.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';

/// The chat beside the video, on a phone that lies.
class ChatPanel extends StatelessWidget {
  const ChatPanel({
    required this.session,
    required this.chat,
    required this.bottom,
    super.key,
  });

  final ClassSession session;
  final ChatView chat;
  final double bottom;

  @override
  Widget build(BuildContext context) {
    final padding = MediaQuery.paddingOf(context);
    return Container(
      width: 288 + padding.right,
      padding: EdgeInsets.only(right: padding.right, top: padding.top),
      decoration: const BoxDecoration(
        color: Palette.panel,
        border: Border(left: BorderSide(color: Color(0x12FFFFFF))),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            decoration: const BoxDecoration(
              border: Border(bottom: BorderSide(color: Color(0x12FFFFFF))),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Text('Chat', style: font(14, weight: FontWeight.w700)),
                ),
                Tap(
                  label: 'Hide chat',
                  onTap: chat.toggle,
                  child: Container(
                    height: 32,
                    padding: const EdgeInsets.symmetric(horizontal: 10),
                    decoration: BoxDecoration(
                      color: Palette.line,
                      borderRadius: BorderRadius.circular(10),
                    ),
                    child: Row(
                      spacing: 5,
                      children: [
                        const AppIcon(AppIcons.hideRight, size: 14),
                        Text('Hide', style: font(12, weight: FontWeight.w600)),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
              child: Align(
                alignment: Alignment.bottomCenter,
                child: ChatMessages(session: session, style: ChatStyle.panel),
              ),
            ),
          ),
          Padding(
            padding: EdgeInsets.fromLTRB(12, 0, 12, bottom),
            child: MessageInput(
              session: session,
              chat: chat,
              redSend: true,
              height: 40,
            ),
          ),
        ],
      ),
    );
  }
}
