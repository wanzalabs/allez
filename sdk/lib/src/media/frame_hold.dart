/// How long one received video's frames are held before they are shown,
/// averaged over about the last second of its WebRTC stats. Used to work
/// out when the frame on screen was captured while WebRTC doesn't say
/// (it does only when the publisher also sends sound).
final class FrameHold {
  static const _window = Duration(seconds: 1);

  ({DateTime at, double total, int frames})? _from;
  ({DateTime at, double total, int frames})? _last;

  /// The hold in ms, from the stats' running totals: seconds held over
  /// all frames ([totalSeconds]) and how many [frames]. Null before the
  /// first frame.
  double? read(num? totalSeconds, num? frames, {DateTime? at}) {
    if (totalSeconds == null || frames == null || frames <= 0) return null;
    final held = (
      at: at ?? DateTime.now(),
      total: totalSeconds.toDouble(),
      frames: frames.toInt(),
    );
    var from = _from;
    final last = _last;
    if (from == null ||
        last == null ||
        held.frames < last.frames ||
        held.total < last.total) {
      _from = _last = from = held;
    } else if (held.at.difference(last.at) >= _window) {
      _from = from = last;
      _last = held;
    }
    final n = held.frames - from.frames;
    // No new frame since (or the first reading): the average so far.
    return n > 0
        ? (held.total - from.total) / n * 1000
        : held.total / held.frames * 1000;
  }
}
