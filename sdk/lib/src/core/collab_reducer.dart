import 'package:allez/src/core/collab_models.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/core/room_event.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;

/// Shared-state and chat part of the reducer (pure).

/// Apply a state/chat server event; null if [payload] isn't one.
({RoomState state, List<RoomEvent> events})? reduceCollab(
  RoomState s,
  String type,
  Object payload,
) {
  switch (payload) {
    case wire.StateChangedEvent(
      :final key,
      :final value,
      :final rev,
      :final roomRev,
      :final by,
    ):
      final shared = {...s.shared};
      final LiveStateEntry? entry;
      if (value == null) {
        shared.remove(key);
        entry = null;
      } else {
        entry = LiveStateEntry(value: value, revision: rev, by: by);
        shared[key] = entry;
      }
      return (
        state: s.copyWith(shared: shared, revision: roomRev),
        events: [SharedStateChanged(key, entry)],
      );
    case wire.ChatMessage() when type == wire.MessageTypes.chatMessage:
      final m = chatFrom(payload);
      final revision = payload.rev ?? s.revision;
      if (s.chat.any((c) => c.id == m.id)) {
        return (state: s.copyWith(revision: revision), events: const []);
      }
      return (
        state: s.copyWith(chat: _capped([...s.chat, m]), revision: revision),
        events: [ChatMessageReceived(m)],
      );
    case wire.ChatDeletedEvent(:final messageId, :final rev):
      return (
        state: s.copyWith(
          chat: s.chat.where((c) => c.id != messageId).toList(),
          revision: rev ?? s.revision,
        ),
        events: [ChatMessageDeleted(messageId)],
      );
    case wire.ChatClearedEvent(:final rev):
      return (
        state: s.copyWith(chat: const [], revision: rev ?? s.revision),
        events: const [ChatCleared()],
      );
    default:
      return null;
  }
}

/// Shared state from a join snapshot.
Map<String, LiveStateEntry> sharedFrom(wire.Snapshot? snap) => {
  for (final MapEntry(:key, value: e)
      in (snap?.state ?? const <String, wire.StateEntry>{}).entries)
    key: LiveStateEntry(value: e.value, revision: e.rev, by: e.by),
};

/// Chat from a join snapshot (the server's tail).
List<LiveChatMessage> chatFromSnapshot(wire.Snapshot? snap) => _capped([
  for (final m in snap?.chatTail ?? const <wire.ChatMessage>[]) chatFrom(m),
]);

/// Events for what changed between [old] and [next] after a rejoin:
/// changed/removed keys, and only *unseen* messages (a message that merely
/// fell out of the server's tail is not reported as deleted).
List<RoomEvent> rebaseCollab(RoomState old, RoomState next) {
  final seen = {for (final m in old.chat) m.id};
  return [
    for (final MapEntry(:key, :value) in next.shared.entries)
      if (old.shared[key]?.revision != value.revision)
        SharedStateChanged(key, value),
    for (final key in old.shared.keys)
      if (!next.shared.containsKey(key)) SharedStateChanged(key, null),
    for (final m in next.chat)
      if (!seen.contains(m.id)) ChatMessageReceived(m),
  ];
}

/// Older messages loaded with `chat.history`, prepended (no events).
RoomState withOlderChat(RoomState s, List<wire.ChatMessage> older) {
  final have = {for (final m in s.chat) m.id};
  final add = [
    for (final m in older)
      if (!have.contains(m.messageId)) chatFrom(m),
  ];
  return s.copyWith(chat: [...add, ...s.chat]);
}

/// Wire message → core model.
LiveChatMessage chatFrom(wire.ChatMessage m) => LiveChatMessage(
  id: m.messageId,
  from: m.from,
  text: m.text,
  sentAt: DateTime.fromMillisecondsSinceEpoch(m.ts, isUtc: true),
  replyTo: m.replyTo,
  mentions: m.mentions ?? const [],
);

List<LiveChatMessage> _capped(List<LiveChatMessage> chat) =>
    chat.length <= RoomState.maxChat
    ? chat
    : chat.sublist(chat.length - RoomState.maxChat);
