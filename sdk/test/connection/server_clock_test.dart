import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('offset is the median of the last 8 ping estimates', () {
    final clock = ServerClock();
    expect(clock.synced, isFalse);
    expect(clock.nowMs(), 0, reason: 'unsynced: the server stamps samples');
    // Server 3 s ahead, 100 ms each way: ((t1-t0)+(t2-t3))/2 = 3000.
    clock.add(t0: 1000, t1: 4100, t2: 4100, t3: 1200);
    expect(clock.offset, const Duration(seconds: 3));
    // An outlier (a slow pong) doesn't move the median.
    clock
      ..add(t0: 2000, t1: 5100, t2: 5100, t3: 2200)
      ..add(t0: 3000, t1: 9000, t2: 9000, t3: 3200);
    expect(clock.offset, const Duration(seconds: 3));
    final now = DateTime.now().millisecondsSinceEpoch;
    expect(clock.nowMs() - now, closeTo(3000, 50));
  });

  test('keeps only the last 8', () {
    final clock = ServerClock();
    for (var i = 0; i < 8; i++) {
      clock.add(t0: 0, t1: 1000, t2: 1000, t3: 0);
    }
    for (var i = 0; i < 5; i++) {
      clock.add(t0: 0, t1: 5000, t2: 5000, t3: 0);
    }
    expect(clock.offset, const Duration(seconds: 5));
  });
}
