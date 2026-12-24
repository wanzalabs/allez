import 'package:allez/src/media/playout_time.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const ntp = 2208988800000;
  const captured = 1797965194900;
  final now = DateTime.fromMillisecondsSinceEpoch(1700000000000);

  int? read(Object? value, {int ageMs = 0}) => playoutCaptureMs(
    value,
    readAtUs: (now.microsecondsSinceEpoch - ageMs * 1000).toDouble(),
    now: now,
  );

  test('is unknown until WebRTC says', () {
    expect(read(null), isNull);
    expect(read(0), isNull);
  });

  test("is WebRTC's own for a reading made now", () {
    expect(read(captured + ntp), captured);
    expect(read((captured + ntp).toDouble()), captured);
  });

  test('allows for a reading made a moment ago', () {
    expect(read(captured + ntp, ageMs: 40), captured + 40);
  });

  test("a device clock that was changed isn't an age", () {
    expect(read(captured + ntp, ageMs: 5000), captured);
    expect(read(captured + ntp, ageMs: -5000), captured);
  });
}
