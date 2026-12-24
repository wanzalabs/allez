/// Options for `LiveRoom.connect`.
final class RoomOptions {
  /// Creates options.
  const RoomOptions({
    this.autoSubscribe = true,
    this.deviceId,
    this.requestTimeout = const Duration(seconds: 10),
    this.simulcast = true,
    this.forceRelay = false,
    this.background = const BackgroundOptions(),
    this.statsInterval = const Duration(seconds: 5),
  });

  /// How often to send this device's WebRTC stats to the server
  /// (`stats.report`, for the session inspector).
  /// [Duration.zero] turns it off.
  final Duration statsInterval;

  /// Subscribe to every remote track as soon as it is published.
  final bool autoSubscribe;

  /// Stable per-install id (store it in your app). A random one is used if
  /// null, which means a reconnect counts as a new device.
  final String? deviceId;

  /// How long to wait for each server reply.
  final Duration requestTimeout;

  /// Send the camera in three qualities so each viewer gets one that fits. Turn
  /// off for weak publisher devices: one stream, as before.
  final bool simulcast;

  /// Send all media and data through the server's TURN relays, never
  /// directly (relay-only ICE). For tests, and for apps that want
  /// every call relayed. Needs the server to have TURN configured.
  final bool forceRelay;

  /// Keep publishing while the app is in the background (Android).
  final BackgroundOptions background;
}

/// Background publishing (Android): while camera or microphone are
/// published, a foreground service keeps them working with the app in the
/// background, and shows this notification. The SDK starts and stops it.
final class BackgroundOptions {
  /// Creates options.
  const BackgroundOptions({
    this.enabled = true,
    this.title = 'Live',
    this.text = 'Your camera and microphone are on',
  });

  /// Off: the camera stops seconds after the app leaves the screen (or
  /// the app runs its own service).
  final bool enabled;

  /// The notification's title.
  final String title;

  /// The notification's text.
  final String text;
}
