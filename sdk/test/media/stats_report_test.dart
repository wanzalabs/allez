import 'package:allez/src/media/mediasoup/stats_report.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart' show StatsReport;

StatsReport s(String id, String type, Map<String, dynamic> v) =>
    StatsReport(id, type, 0, v);

void main() {
  test('transport: the selected pair, RTT in ms, relayed from the local '
      'candidate; nothing before ICE connects', () {
    final b = StatsBuilder();
    expect(
      b.transport('t', [
        s('p', 'candidate-pair', {'state': 'in-progress'}),
      ]),
      isNull,
    );
    final t = b.transport('t', [
      s('c', 'local-candidate', {'candidateType': 'relay'}),
      s('p', 'candidate-pair', {
        'state': 'succeeded',
        'nominated': true,
        'localCandidateId': 'c',
        'currentRoundTripTime': 0.042,
        'availableOutgoingBitrate': 1.5e6,
        'bytesSent': 10,
        'bytesReceived': 20,
      }),
    ]);
    expect(t, {
      'transport_id': 't',
      'rtt_ms': closeTo(42, 0.001),
      'available_out_bps': 1500000,
      'bytes_sent': 10,
      'bytes_received': 20,
      'relayed': true,
    });
  });

  test('inbound: bitrate from the previous report, loss, jitter in ms, '
      'freezes', () {
    final b = StatsBuilder();
    Map<String, dynamic> rtp(int bytes) => {
      'bytesReceived': bytes,
      'packetsLost': 1,
      'packetsReceived': 99,
      'jitter': 0.005,
      'framesPerSecond': 30,
      'frameWidth': 1280,
      'frameHeight': 720,
      'freezeCount': 2,
    };
    final first = b.inbound('cam', [s('r', 'inbound-rtp', rtp(1000))], 0)!;
    expect(first.containsKey('bitrate_bps'), isFalse, reason: 'no previous');
    final next = b.inbound('cam', [s('r', 'inbound-rtp', rtp(126000))], 1000)!;
    expect(next['bitrate_bps'], 1000000);
    expect(next['packet_loss'], closeTo(0.01, 1e-9));
    expect(next['jitter_ms'], closeTo(5, 1e-9));
    expect(
      (next['width'], next['freeze_count'], next['direction']),
      (1280, 2, 'in'),
    );
  });

  test('outbound: layers summed, the largest layer sized', () {
    final b = StatsBuilder();
    List<StatsReport> layers(int scale) => [
      s('a', 'outbound-rtp', {
        'bytesSent': 100 * scale,
        'frameWidth': 320,
        'framesPerSecond': 15,
      }),
      s('b', 'outbound-rtp', {
        'bytesSent': 1000 * scale,
        'frameWidth': 1280,
        'frameHeight': 720,
        'framesPerSecond': 30,
      }),
    ];
    b.outbound('cam', layers(1), 0);
    final out = b.outbound('cam', layers(2), 1000)!;
    expect(out, {
      'track_id': 'cam',
      'direction': 'out',
      'bitrate_bps': 8800,
      'fps': 30,
      'width': 1280,
      'height': 720,
    });
  });
}
