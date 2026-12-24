import 'package:allez/src/protocol/generated/common.g.dart';

/// Base of every error the SDK throws. Third-party (WebRTC, mediasoup)
/// exception types never leak through the public API.
sealed class AllezException implements Exception {
  const AllezException(this.message);

  /// Human-readable description.
  final String message;

  @override
  String toString() => 'AllezException: $message';
}

/// The call needs a connected room.
final class NotConnectedException extends AllezException {
  /// Creates the exception.
  const NotConnectedException([super.message = 'not connected']);
}

/// The server did not answer in time.
final class RequestTimeoutException extends AllezException {
  /// Creates the exception.
  const RequestTimeoutException(super.message);
}

/// The server rejected a request.
final class ServerException extends AllezException {
  /// Creates the exception.
  const ServerException(this.code, super.message, {this.reason});

  /// Protocol error code.
  final ErrorCode code;

  /// Machine-readable detail for some errors (`banned`,
  /// `muted_by_moderator`, ...).
  final String? reason;

  /// The server refused for lack of permission.
  bool get isForbidden => code == ErrorCode.forbidden;
}

/// Camera or microphone permission was denied, or no device exists.
final class MediaDeviceException extends AllezException {
  /// Creates the exception.
  const MediaDeviceException(super.message, {this.denied = false});

  /// The person, or a setting of the phone, doesn't allow it. They can
  /// change that in the phone's settings.
  final bool denied;
}

/// WebRTC negotiation failed.
final class MediaNegotiationException extends AllezException {
  /// Creates the exception.
  const MediaNegotiationException(super.message);
}

/// The connection to the server failed or was closed.
final class ConnectionException extends AllezException {
  /// Creates the exception.
  const ConnectionException(super.message, {this.closeCode});

  /// WebSocket close code, if the server closed it.
  final int? closeCode;
}
