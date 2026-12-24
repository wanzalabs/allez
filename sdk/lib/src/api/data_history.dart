import 'package:allez/src/api/room_data.dart';

/// Recent samples per publisher of one topic, for `atFrame`: video plays later
/// than data arrives, so the sample for the frame on screen is usually not the
/// newest.
final class DataHistory {
  /// How far back samples are kept, from each publisher's newest.
  static const keep = Duration(seconds: 10);

  /// Most samples kept per publisher.
  static const maxPerPublisher = 300;

  final _byPublisher = <String, List<DataSample>>{};

  /// A sample arrived.
  void add(DataSample s) {
    final oldest = s.ts.subtract(keep);
    final list = _byPublisher.putIfAbsent(s.from, () => [])
      ..add(s)
      ..removeWhere((x) => x.ts.isBefore(oldest));
    if (list.length > maxPerPublisher) {
      list.removeRange(0, list.length - maxPerPublisher);
    }
  }

  /// A publisher left.
  void remove(String userId) => _byPublisher.remove(userId);

  /// Each publisher's newest sample captured at or before [captureMs]
  /// (server time).
  Map<String, DataSample> at(int captureMs) => {
    for (final MapEntry(key: user, value: samples) in _byPublisher.entries)
      if (_newestUpTo(samples, captureMs) case final s?) user: s,
  };

  static DataSample? _newestUpTo(List<DataSample> samples, int captureMs) {
    DataSample? best;
    for (final s in samples) {
      final ms = s.ts.millisecondsSinceEpoch;
      if (ms <= captureMs &&
          (best == null || ms >= best.ts.millisecondsSinceEpoch)) {
        best = s;
      }
    }
    return best;
  }
}
