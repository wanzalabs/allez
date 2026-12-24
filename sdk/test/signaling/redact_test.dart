import 'package:allez/src/signaling/signal_client.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('debug logs hide TURN credentials and tokens', () {
    const frame =
        '{"t":"ok","d":{"ice_servers":[{"urls":["turn:x"],'
        '"username":"1:ab","credential":"c2VjcmV0"}],"token":"ey.J.w"}}';
    final out = redact(frame);
    expect(out, isNot(contains('c2VjcmV0')));
    expect(out, isNot(contains('ey.J.w')));
    expect(out, contains('"username":"1:ab"'), reason: 'the rest stays');
  });
}
