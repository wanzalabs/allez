import 'package:flutter_webrtc/flutter_webrtc.dart' show StatsReport;

/// Builds `stats.report` entries from WebRTC stats. Bitrates are
/// deltas since the previous report, per key.
final class StatsBuilder {
  final _last = <String, (int bytes, int atMs)>{};

  int? _bps(String key, int? bytes, int nowMs) {
    if (bytes == null) return null;
    final prev = _last[key];
    _last[key] = (bytes, nowMs);
    if (prev == null || nowMs <= prev.$2 || bytes < prev.$1) return null;
    return ((bytes - prev.$1) * 8000 / (nowMs - prev.$2)).round();
  }

  /// A transport's selected candidate pair: RTT, bytes, available
  /// bitrate, and whether it is relayed (TURN). Null before ICE connects.
  Map<String, Object?>? transport(String id, List<StatsReport> stats) {
    final byId = {for (final s in stats) s.id: s};
    StatsReport? pair;
    for (final s in stats) {
      if (s.type != 'candidate-pair') continue;
      final v = s.values;
      if (v['state'] == 'succeeded' && (v['nominated'] ?? true) == true) {
        pair = s;
        if (v['selected'] == true) break;
      }
    }
    if (pair == null) return null;
    final v = pair.values;
    final local = byId[v['localCandidateId']]?.values;
    return _clean({
      'transport_id': id,
      'rtt_ms': ((_num(v['currentRoundTripTime']) ?? 0) * 1000).clamp(0, 1e6),
      'available_out_bps': _int(v['availableOutgoingBitrate']),
      'available_in_bps': _int(v['availableIncomingBitrate']),
      'bytes_sent': _int(v['bytesSent']) ?? 0,
      'bytes_received': _int(v['bytesReceived']) ?? 0,
      'relayed': local == null ? null : local['candidateType'] == 'relay',
    });
  }

  /// A received track (`inbound-rtp`).
  Map<String, Object?>? inbound(
    String trackId,
    List<StatsReport> stats,
    int nowMs,
  ) {
    for (final s in stats) {
      if (s.type != 'inbound-rtp') continue;
      final v = s.values;
      final lost = _int(v['packetsLost']) ?? 0;
      final received = _int(v['packetsReceived']) ?? 0;
      return _clean({
        'track_id': trackId,
        'direction': 'in',
        'bitrate_bps': _bps('in:$trackId', _int(v['bytesReceived']), nowMs),
        'packet_loss': lost + received == 0
            ? null
            : (lost / (lost + received)).clamp(0.0, 1.0),
        'jitter_ms': _num(v['jitter']) == null
            ? null
            : _num(v['jitter'])! * 1000,
        'fps': _num(v['framesPerSecond']),
        'width': _int(v['frameWidth']),
        'height': _int(v['frameHeight']),
        'frames_dropped': _int(v['framesDropped']),
        'freeze_count': _int(v['freezeCount']),
      });
    }
    return null;
  }

  /// A published track (`outbound-rtp`, one per simulcast layer): total
  /// bitrate, the largest layer's size and fps.
  Map<String, Object?>? outbound(
    String trackId,
    List<StatsReport> stats,
    int nowMs,
  ) {
    var bytes = 0;
    var any = false;
    Map<dynamic, dynamic>? top;
    for (final s in stats) {
      if (s.type != 'outbound-rtp') continue;
      any = true;
      final v = s.values;
      bytes += _int(v['bytesSent']) ?? 0;
      if (top == null ||
          (_int(v['frameWidth']) ?? 0) > (_int(top['frameWidth']) ?? 0)) {
        top = v;
      }
    }
    if (!any) return null;
    return _clean({
      'track_id': trackId,
      'direction': 'out',
      'bitrate_bps': _bps('out:$trackId', bytes, nowMs),
      'fps': _num(top?['framesPerSecond']),
      'width': _int(top?['frameWidth']),
      'height': _int(top?['frameHeight']),
    });
  }
}

num? _num(Object? v) => v is num && v.isFinite && v >= 0 ? v : null;
int? _int(Object? v) => _num(v)?.round();
Map<String, Object?> _clean(Map<String, Object?> m) =>
    m..removeWhere((_, v) => v == null);
