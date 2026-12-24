/// From the NTP epoch (1900) to Unix's (1970), in ms.
const _ntpToUnixMs = 2208988800000;

/// An older reading than this is a clock that jumped, not a reading kept
/// for a moment.
const _maxAgeMs = 1000;

/// When the frame now playing was captured (server time, Unix ms), from
/// WebRTC's `estimatedPlayoutTimestamp` ([ntpMs]). Null while WebRTC doesn't
/// know.
///
/// WebRTC may answer with a reading up to about 50 ms old, so its age is
/// added: the video has moved on by that much. [readAtUs] is when the
/// reading was made and [now] the time now, both by this device's clock.
int? playoutCaptureMs(
  Object? ntpMs, {
  required double readAtUs,
  DateTime? now,
}) {
  if (ntpMs is! num || ntpMs <= _ntpToUnixMs) return null;
  final nowUs = (now ?? DateTime.now()).microsecondsSinceEpoch;
  final ageMs = (nowUs - readAtUs) / 1000;
  final late = ageMs > 0 && ageMs <= _maxAgeMs ? ageMs : 0;
  return (ntpMs - _ntpToUnixMs + late).toInt();
}
