import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:allez/allez.dart';

/// Data-track demo (`--dart-define=ALLEZ_DATA=<topic>`):
/// subscribes to the topic and logs each sample (`ALLEZ_DATA`); if the
/// token allows `publish:data:<topic>`, publishes a counter at 5 Hz.
final class DataDemo {
  /// Starts the demo for [topic] in [room].
  DataDemo(this.room, this.topic) {
    _sub = room.data
        .samples(topic)
        .listen(
          (s) => debugPrint(
            'ALLEZ_DATA from=${s.from} seq=${s.seq} '
            'age_ms=${room.clock.now().difference(s.ts).inMilliseconds} '
            'clock_offset_ms=${room.clock.offset.inMilliseconds} '
            'payload=${s.payload}',
          ),
          onError: (Object e) =>
              debugPrint('ALLEZ_DATA subscribe failed: $e'),
        );
    room.data.aggregates(topic).addListener(_logAggregates);
    _frameTimer = Timer.periodic(
      const Duration(seconds: 1),
      (_) => _logAtFrame(),
    );
    final caps = room.state.value.capabilities;
    if (caps.contains('publish:data:$topic')) unawaited(_publish());
  }

  /// The room.
  final LiveRoom room;

  /// The topic.
  final String topic;
  late final StreamSubscription<DataSample> _sub;
  Timer? _timer;
  Timer? _frameTimer;
  DataPublisher? _publisher;

  Future<void> _publish() async {
    try {
      final p = _publisher = await room.data.publish(topic);
      var n = 0;
      _timer = Timer.periodic(const Duration(milliseconds: 200), (_) async {
        n++;
        try {
          await p.send({'n': n});
          debugPrint('ALLEZ_DATA sent n=$n');
        } on AllezException catch (e) {
          debugPrint('ALLEZ_DATA send failed: ${e.message}');
        }
      });
    } on AllezException catch (e) {
      debugPrint('ALLEZ_DATA publish failed: ${e.message}');
    }
  }

  /// The sample for the frame on screen vs the newest.
  Future<void> _logAtFrame() async {
    final video = room.subscriptions.value.entries
        .where((e) => e.value.track.kind == 'video')
        .map((e) => e.key)
        .firstOrNull;
    if (video == null) return;
    final frame = (await room.inboundVideo(video)).playoutCaptureMs;
    final at = await room.data.atFrame(topic, video);
    final latest = room.data.latest(topic).value;
    for (final MapEntry(key: user, value: s) in latest.entries) {
      final pick = at[user];
      debugPrint(
        'ALLEZ_ATFRAME from=$user frame_capture=$frame '
        'latest_seq=${s.seq} latest_ts=${s.ts.millisecondsSinceEpoch} '
        'frame_seq=${pick?.seq} frame_ts=${pick?.ts.millisecondsSinceEpoch}',
      );
    }
  }

  void _logAggregates() =>
      debugPrint('ALLEZ_AGG ${room.data.aggregates(topic).value}');

  /// Stop.
  Future<void> dispose() async {
    _frameTimer?.cancel();
    room.data.aggregates(topic).removeListener(_logAggregates);
    _timer?.cancel();
    await _sub.cancel();
    await _publisher?.close();
  }
}
