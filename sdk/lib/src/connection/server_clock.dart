/// The server's clock, estimated from keepalive pings:
/// offset = ((t1 − t0) + (t2 − t3)) / 2, the median of the last 8.
final class ServerClock {
  final _samples = <int>[];
  int? _offsetMs;

  /// How many offsets the median is taken over.
  static const window = 8;

  /// Whether at least one ping has been answered.
  bool get synced => _offsetMs != null;

  /// Server time minus local time (zero until [synced]).
  Duration get offset => Duration(milliseconds: _offsetMs ?? 0);

  /// The server's time now, in Unix milliseconds; 0 until [synced] (a
  /// sample stamped 0 is stamped by the server on arrival instead).
  int nowMs() =>
      synced ? DateTime.now().millisecondsSinceEpoch + _offsetMs! : 0;

  /// The server's time now (the local time until [synced]).
  DateTime now() => DateTime.now().add(offset);

  /// A ping sent at local [t0], received by the server at [t1], answered
  /// at server [t2], and the answer received at local [t3].
  void add({
    required int t0,
    required int t1,
    required int t2,
    required int t3,
  }) {
    _samples.add(((t1 - t0) + (t2 - t3)) ~/ 2);
    if (_samples.length > window) _samples.removeAt(0);
    final sorted = [..._samples]..sort();
    _offsetMs = sorted[sorted.length ~/ 2];
  }
}
