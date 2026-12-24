import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// Whether the chat is on screen, and what came while it wasn't.
class ChatView extends ChangeNotifier {
  ChatView(this.session);

  final ClassSession session;
  String? _lastSeen;
  var _hiddenSince = false;

  bool get shown => !_hiddenSince;

  /// The message the coach answers.
  LiveChatMessage? replyTo;

  /// How many messages came since the chat was hidden.
  int get unread {
    if (shown) return 0;
    final all = session.state.chat;
    return all.length - 1 - all.lastIndexWhere((m) => m.id == _lastSeen);
  }

  void toggle() {
    _hiddenSince = !_hiddenSince;
    _lastSeen = session.state.chat.lastOrNull?.id;
    notifyListeners();
  }

  void reply(LiveChatMessage? message) {
    replyTo = message;
    notifyListeners();
  }
}

/// Where a message is written. [redSend] shows send as a red circle.
class MessageInput extends StatefulWidget {
  const MessageInput({
    required this.session,
    required this.chat,
    this.glass = false,
    this.redSend = false,
    this.height = 44,
    super.key,
  });

  final ClassSession session;
  final ChatView chat;
  final bool glass;
  final bool redSend;
  final double height;

  @override
  State<MessageInput> createState() => _MessageInputState();
}

class _MessageInputState extends State<MessageInput> {
  final _text = TextEditingController();
  final _focus = FocusNode();
  LiveChatMessage? _replyTo;

  @override
  void initState() {
    super.initState();
    widget.chat.addListener(_onChat);
  }

  void _onChat() {
    if (widget.chat.replyTo == _replyTo) return;
    setState(() => _replyTo = widget.chat.replyTo);
    if (_replyTo != null) _focus.requestFocus();
  }

  @override
  void dispose() {
    widget.chat.removeListener(_onChat);
    _text.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _send() {
    final text = _text.text.trim();
    if (text.isEmpty) return;
    widget.session.send(text, replyTo: _replyTo);
    _text.clear();
    widget.chat.reply(null);
  }

  @override
  Widget build(BuildContext context) {
    final size = widget.height > 40 ? 14.0 : 12.0;
    final replyTo = _replyTo;
    final row = Row(
      children: [
        if (replyTo != null)
          Tap(
            label: 'Stop replying',
            onTap: () => widget.chat.reply(null),
            child: const Padding(
              padding: EdgeInsets.only(right: 8),
              child: AppIcon(AppIcons.close, size: 14, color: Palette.redText),
            ),
          ),
        Expanded(
          child: TextField(
            controller: _text,
            focusNode: _focus,
            style: font(size),
            cursorColor: Palette.red,
            textInputAction: TextInputAction.send,
            textCapitalization: TextCapitalization.sentences,
            onEditingComplete: _send, // keeps the keyboard open
            decoration: InputDecoration.collapsed(
              hintText: replyTo == null
                  ? 'Message the class'
                  : 'Reply to ${widget.session.nameOf(replyTo.from)}',
              hintStyle: font(size, color: Palette.muted),
            ),
          ),
        ),
        Tap(
          label: 'Send',
          onTap: _send,
          child: widget.redSend
              ? Container(
                  width: widget.height - 10,
                  height: widget.height - 10,
                  alignment: Alignment.center,
                  decoration: const BoxDecoration(
                    color: Palette.red,
                    shape: BoxShape.circle,
                  ),
                  child: const AppIcon(AppIcons.send, size: 14),
                )
              : const Padding(
                  padding: EdgeInsets.all(8),
                  child: AppIcon(AppIcons.send, color: Palette.soft),
                ),
        ),
      ],
    );
    final padding = EdgeInsets.only(left: size + 2, right: 4);
    return widget.glass
        ? Glass(height: widget.height, padding: padding, child: row)
        : Container(
            height: widget.height,
            padding: padding,
            decoration: BoxDecoration(
              color: Palette.control,
              borderRadius: BorderRadius.circular(999),
              border: Border.all(color: Palette.line),
            ),
            child: row,
          );
  }
}

/// "Hide chat", above the messages.
class HideChat extends StatelessWidget {
  const HideChat(this.chat, {super.key});

  final ChatView chat;

  @override
  Widget build(BuildContext context) => Tap(
    label: 'Hide chat',
    onTap: chat.toggle,
    child: Container(
      height: 26,
      padding: const EdgeInsets.symmetric(horizontal: 10),
      decoration: BoxDecoration(
        color: const Color(0x80000000),
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: const Color(0x1AFFFFFF)),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 4,
        children: [
          const AppIcon(AppIcons.down, size: 12, color: Color(0xFFD4D4D8)),
          Text(
            'Hide chat',
            style: font(
              11,
              weight: FontWeight.w600,
              color: const Color(0xFFD4D4D8),
            ),
          ),
        ],
      ),
    ),
  );
}

/// "Show chat", with how many messages are new.
class ShowChat extends StatelessWidget {
  const ShowChat(this.chat, {this.glass = false, super.key});

  final ChatView chat;
  final bool glass;

  @override
  Widget build(BuildContext context) {
    final row = Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 8,
      children: [
        const AppIcon(AppIcons.chat, size: 16),
        Text('Show chat', style: font(13, weight: FontWeight.w600)),
        if (chat.unread > 0) CountBadge(chat.unread),
      ],
    );
    const padding = EdgeInsets.symmetric(horizontal: 14);
    return Tap(
      label: 'Show chat, ${chat.unread} new messages',
      onTap: chat.toggle,
      child: glass
          ? Glass(height: 44, padding: padding, child: row)
          : Container(
              height: 44,
              padding: padding,
              decoration: BoxDecoration(
                color: Palette.control,
                borderRadius: BorderRadius.circular(999),
              ),
              child: row,
            ),
    );
  }
}

/// The round button for the chat; white while the chat is open.
class ChatToggle extends StatelessWidget {
  const ChatToggle(this.chat, {super.key});

  final ChatView chat;

  @override
  Widget build(BuildContext context) => RoundButton(
    icon: AppIcons.chat,
    label: chat.shown ? 'Hide chat' : 'Show chat',
    color: chat.shown ? Palette.text : const Color(0x1FFFFFFF),
    iconColor: chat.shown ? Palette.background : Palette.text,
    badge: chat.unread,
    onTap: chat.toggle,
  );
}
