import 'package:allez/src/media/frame_hold.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  DateTime at(int ms) => DateTime.fromMillisecondsSinceEpoch(ms);

  test('nothing before the first frame', () {
    expect(FrameHold().read(null, null), isNull);
    expect(FrameHold().read(0, 0), isNull);
  });

  test('averages recent frames, not the whole call', () {
    final h = FrameHold();
    // 100 frames held 50 ms each, then 30 a second held 1 s each.
    expect(h.read(5, 100, at: at(0)), closeTo(50, 0.01));
    expect(h.read(35, 130, at: at(1000)), closeTo(1000, 0.01));
    expect(h.read(65, 160, at: at(2000)), closeTo(1000, 0.01));
    // Held less again: follows within about a second.
    expect(h.read(68, 190, at: at(3000)), closeTo(100, 0.01));
  });

  test('starts over when the counters do (a new consumer)', () {
    final h = FrameHold()..read(65, 160, at: at(0));
    expect(h.read(0.2, 10, at: at(500)), closeTo(20, 0.01));
  });
}
