import 'package:flutter/material.dart';
import 'package:allez/allez.dart';

/// Recent chat plus a send box, and the shared `tick` value.
class ChatPanel extends StatefulWidget {
  /// Creates the panel.
  const ChatPanel(this.room, {super.key});

  /// The room.
  final LiveRoom room;

  @override
  State<ChatPanel> createState() => _ChatPanelState();
}

class _ChatPanelState extends State<ChatPanel> {
  final _input = TextEditingController();

  Future<void> _send() async {
    final text = _input.text.trim();
    if (text.isEmpty) return;
    _input.clear();
    try {
      await widget.room.chat.send(text);
    } on AllezException catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('not sent: ${e.message}')));
      }
    }
  }

  @override
  void dispose() {
    _input.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final room = widget.room;
    return Material(
      color: Colors.black54,
      child: Padding(
        padding: const EdgeInsets.all(8),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ValueListenableBuilder(
              valueListenable: room.shared.values,
              builder: (_, values, _) => Text(
                'tick: ${values['tick']?.value ?? '-'}',
                key: const Key('tick'),
                style: const TextStyle(color: Colors.white70),
              ),
            ),
            SizedBox(
              height: 120,
              child: ValueListenableBuilder(
                valueListenable: room.chat.messages,
                builder: (_, messages, _) => ListView(
                  reverse: true,
                  children: [
                    for (final m in messages.reversed.take(20))
                      Text(
                        '${m.from}: ${m.text}',
                        style: const TextStyle(color: Colors.white),
                      ),
                  ],
                ),
              ),
            ),
            Row(
              children: [
                Expanded(
                  child: TextField(
                    key: const Key('chat_input'),
                    controller: _input,
                    style: const TextStyle(color: Colors.white),
                    decoration: const InputDecoration(
                      hintText: 'Say something',
                    ),
                    onSubmitted: (_) => _send(),
                  ),
                ),
                IconButton(
                  key: const Key('chat_send'),
                  onPressed: _send,
                  icon: const Icon(Icons.send, color: Colors.white),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
