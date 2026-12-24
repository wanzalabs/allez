import 'package:allez/src/api/derived.dart';
import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/core/collab_models.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/util/ids.dart';
import 'package:allez/src/util/logger.dart';
import 'package:flutter/foundation.dart';

/// Room chat.
///
/// Messages appear in [messages] when the server broadcasts them (your own
/// included), so every participant sees the same order.
final class RoomChat {
  /// Created by `LiveRoom`.
  RoomChat(this._port);

  final RoomPort _port;
  late final DerivedListenable<List<LiveChatMessage>> _messages =
      DerivedListenable(_port.state, (s) => s.chat);

  /// Recent messages, oldest first.
  ValueListenable<List<LiveChatMessage>> get messages => _messages;

  /// Send a message; returns its server id.
  ///
  /// Throws [NotConnectedException] while reconnecting. A send that was in
  /// flight when the connection dropped (or whose reply never came) is
  /// retried once after reconnecting,
  /// with the same idempotency key, so it is never lost or doubled.
  Future<String> send(
    String text, {
    String? replyTo,
    List<String> mentions = const [],
  }) async {
    final payload = {
      'text': text,
      'client_msg_id': randomId(),
      'reply_to': ?replyTo,
      if (mentions.isNotEmpty) 'mentions': mentions,
    };
    try {
      return await _send(_signal(), payload);
    } on Object catch (e) {
      // Only a send whose reply was lost is retried (same idempotency key).
      if (e is! ConnectionException && e is! RequestTimeoutException) rethrow;
      Log.d('chat send interrupted; retrying after reconnect');
      await _port.untilConnected(const Duration(seconds: 30));
      return _send(_signal(), payload);
    }
  }

  Future<String> _send(
    SignalClient signal,
    Map<String, dynamic> payload,
  ) async {
    final reply = await signal.request<wire.ChatSendResult>(
      wire.MessageTypes.chatSend,
      payload,
    );
    return reply.messageId;
  }

  /// Delete a message (moderators).
  Future<void> delete(String messageId) => _signal().request<wire.Empty>(
    wire.MessageTypes.chatDelete,
    {'message_id': messageId},
  );

  /// Delete all messages (moderators).
  Future<void> clear() =>
      _signal().request<wire.Empty>(wire.MessageTypes.chatClear, {});

  /// Load up to [limit] messages older than the oldest one held.
  /// Returns whether even older messages exist.
  Future<bool> loadOlder({int limit = 50}) async {
    final oldest = _port.state.value.chat.firstOrNull;
    final reply = await _signal().request<wire.ChatHistoryResult>(
      wire.MessageTypes.chatHistory,
      {'before': ?oldest?.id, 'limit': limit},
    );
    _port.applyChatHistory(reply.messages);
    return reply.hasMore;
  }

  SignalClient _signal() =>
      _port.signal ?? (throw const NotConnectedException());
}
