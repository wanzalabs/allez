/// Example configuration, passed with --dart-define (never hard-code tokens).
///
/// ```sh
/// flutter run \
///   --dart-define=ALLEZ_URL=ws://10.0.2.2:7880/v0/ws \
///   --dart-define=ALLEZ_TOKEN=<token from devtoken> \
///   --dart-define=ALLEZ_ROLE=host \
///   --dart-define=ALLEZ_CAMERA=back
/// ```
abstract final class ExampleConfig {
  /// Server WebSocket URL.
  static const url = String.fromEnvironment(
    'ALLEZ_URL',
    defaultValue: 'ws://10.0.2.2:7880/v0/ws',
  );

  /// Access token minted by your backend (or `devtoken` locally).
  static const token = String.fromEnvironment('ALLEZ_TOKEN');

  /// `host` publishes the camera; `viewer` watches.
  static const role = String.fromEnvironment(
    'ALLEZ_ROLE',
    defaultValue: 'viewer',
  );

  /// `front` or `back` camera (Android emulators often only have `back`).
  static const camera = String.fromEnvironment(
    'ALLEZ_CAMERA',
    defaultValue: 'front',
  );

  /// Auto mode for scripted device tests: the host posts a numbered chat
  /// message and bumps the shared `tick` key every 5 s.
  static const auto = bool.fromEnvironment('ALLEZ_AUTO');

  /// Scripted scenario for device tests (`cohost`), or empty.
  static const script = String.fromEnvironment('ALLEZ_SCRIPT');

  /// Whether this instance publishes.
  static bool get isHost => role == 'host';

  /// Publishes media on joining: hosts and co-hosts.
  static bool get isPublisher => role == 'host' || role == 'cohost';

  /// Also publish the microphone (`--dart-define=ALLEZ_MIC=true`).
  static const mic = bool.fromEnvironment('ALLEZ_MIC');

  /// A data topic to show (and publish to, if allowed):
  /// `--dart-define=ALLEZ_DATA=hr`.
  static const data = String.fromEnvironment('ALLEZ_DATA');

  /// Relay-only ICE through the server's TURN relays
  /// (`--dart-define=ALLEZ_RELAY=true`).
  static const relay = bool.fromEnvironment('ALLEZ_RELAY');

  /// Starting layout: `stage` (default), `grid`, `scene` (the host's
  /// scene), or `list` (one tile per track; device scripts use it). `--dart-define=ALLEZ_LAYOUT=grid`.
  static const layout = String.fromEnvironment(
    'ALLEZ_LAYOUT',
    defaultValue: script == '' ? 'stage' : 'list',
  );
}
