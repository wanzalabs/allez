import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

void main() {
  test('stats.report goes out on the interval, with the level, '
      'unacknowledged; none after leaving', () async {
    final server = FakeServer();
    final room = await connectTo(
      server,
      options: const RoomOptions(statsInterval: Duration(milliseconds: 50)),
    );
    await Future<void>.delayed(const Duration(milliseconds: 180));
    final reports = server.of('stats.report');
    expect(reports.length, greaterThanOrEqualTo(2));
    final r = FakeServer.payload(reports.first);
    expect(r['level'], 0);
    expect((r['transports'] as List).single, containsPair('rtt_ms', 30.0));
    expect(reports.first['id'], isNull, reason: 'a notification');
    await room.disconnect();
    final after = server.of('stats.report').length;
    await Future<void>.delayed(const Duration(milliseconds: 120));
    expect(server.of('stats.report').length, after);
  });

  test('Duration.zero turns it off', () async {
    final server = FakeServer();
    final room = await connectTo(
      server,
      options: const RoomOptions(statsInterval: Duration.zero),
    );
    await Future<void>.delayed(const Duration(milliseconds: 100));
    expect(server.of('stats.report'), isEmpty);
    await room.disconnect();
  });
}
