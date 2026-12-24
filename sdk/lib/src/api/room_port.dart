import 'package:allez/src/connection/server_clock.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:flutter/foundation.dart';

/// What the room's sub-APIs (shared state, chat) need from the room.
/// Internal: implemented by `LiveRoom`, faked in tests.
abstract interface class RoomPort {
  /// The current connection, or null while reconnecting / disconnected.
  SignalClient? get signal;

  /// Room state.
  ValueListenable<RoomState> get state;

  /// The media engine while joined (data channels use it), else null.
  MediaEngine? get media;

  /// The server's clock (data samples are stamped with it).
  ServerClock get clock;

  /// When the frame of subscribed video track [trackId] now on screen was
  /// captured, in server time (Unix ms); null if unknown.
  Future<int?> frameCaptureMs(String trackId);

  /// Completes when the room is connected again (throws on timeout or if
  /// the room is closed for good).
  Future<void> untilConnected(Duration timeout);

  /// Merge older chat loaded with `chat.history`.
  void applyChatHistory(List<wire.ChatMessage> older);
}
