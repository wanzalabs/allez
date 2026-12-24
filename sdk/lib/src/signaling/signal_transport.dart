import 'dart:async';

import 'package:web_socket_channel/web_socket_channel.dart';

/// A bidirectional text pipe to the server. Abstracted so the signal client
/// can be tested with a fake.
abstract interface class SignalTransport {
  /// Incoming text frames. Completes when the connection closes.
  Stream<String> get incoming;

  /// Send one text frame.
  void send(String frame);

  /// Close code from the server, once closed.
  int? get closeCode;

  /// Close the connection.
  Future<void> close([int code = 4000]);
}

/// Opens [SignalTransport]s.
typedef SignalConnector = Future<SignalTransport> Function(Uri url);

/// Protocol subprotocol name.
const allezSubprotocol = 'allez.v0';

/// Real WebSocket transport.
final class WebSocketSignalTransport implements SignalTransport {
  WebSocketSignalTransport._(this._channel);

  final WebSocketChannel _channel;

  /// Connect to [url] with the Allez subprotocol.
  static Future<SignalTransport> connect(Uri url) async {
    final channel = WebSocketChannel.connect(
      url,
      protocols: const [allezSubprotocol],
    );
    await channel.ready;
    return WebSocketSignalTransport._(channel);
  }

  @override
  Stream<String> get incoming =>
      _channel.stream.where((m) => m is String).cast<String>();

  @override
  void send(String frame) => _channel.sink.add(frame);

  @override
  int? get closeCode => _channel.closeCode;

  @override
  Future<void> close([int code = 4000]) => _channel.sink.close(code);
}
