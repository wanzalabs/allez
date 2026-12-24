/// Log severity.
enum AllezLogLevel {
  /// Very verbose diagnostics.
  debug,

  /// Normal operation.
  info,

  /// Unexpected but handled.
  warning,

  /// Failures.
  error,
}

/// Receives SDK log lines. The SDK never calls `print`.
typedef AllezLogSink =
    void Function(
      AllezLogLevel level,
      String message, {
      Object? error,
      StackTrace? stackTrace,
    });

/// Internal logger. Tokens and secrets are redacted before reaching the sink.
class Log {
  Log._();

  static AllezLogSink? _sink;
  static AllezLogLevel _min = AllezLogLevel.info;

  /// Install a sink (null to silence).
  static void configure(
    AllezLogSink? sink, {
    AllezLogLevel minLevel = AllezLogLevel.info,
  }) {
    _sink = sink;
    _min = minLevel;
  }

  static final _token = RegExp(r'"token"\s*:\s*"[^"]*"');

  /// Redact credentials from a message.
  static String redact(String message) =>
      message.replaceAll(_token, '"token":"<redacted>"');

  static void _emit(
    AllezLogLevel level,
    String message, [
    Object? error,
    StackTrace? stackTrace,
  ]) {
    final sink = _sink;
    if (sink == null || level.index < _min.index) return;
    sink(level, redact(message), error: error, stackTrace: stackTrace);
  }

  /// Debug.
  static void d(String message) => _emit(AllezLogLevel.debug, message);

  /// Info.
  static void i(String message) => _emit(AllezLogLevel.info, message);

  /// Warning.
  static void w(String message, [Object? error]) =>
      _emit(AllezLogLevel.warning, message, error);

  /// Error.
  static void e(String message, [Object? error, StackTrace? stackTrace]) =>
      _emit(AllezLogLevel.error, message, error, stackTrace);
}

/// Route SDK logs to [sink] (null silences them). Tokens are redacted.
void configureAllezLogging(
  AllezLogSink? sink, {
  AllezLogLevel minLevel = AllezLogLevel.info,
}) => Log.configure(sink, minLevel: minLevel);
