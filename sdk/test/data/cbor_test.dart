import 'dart:convert';
import 'dart:typed_data';

import 'package:allez/src/data/cbor.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('round trips the value kinds samples use', () {
    final values = <Object?>[
      0,
      23,
      24,
      255,
      65536,
      4294967296,
      -1,
      -1000,
      1.5,
      -0.25,
      'bpm',
      'Ā',
      true,
      false,
      null,
      Uint8List.fromList([1, 2, 3]),
      [1, 'a', null],
      {'bpm': 150, 'zone': 3, 'kcal': 12.5},
    ];
    for (final v in values) {
      expect(Cbor.decode(Cbor.encode(v)), v, reason: '$v');
    }
  });

  test('decodes the protocol example sample', () {
    final v = Cbor.decode(base64.decode('hQAHGgABhqAbAAABmyycTwChY2JwbRid'));
    expect(v, isA<List<Object?>>());
    final [ver, topic, seq, ts, payload] = v! as List<Object?>;
    expect([ver, topic, seq], [0, 7, 100000]);
    expect(ts, isA<int>());
    expect(payload, {'bpm': 157});
  });

  test('half and single floats decode', () {
    expect(Cbor.decode(Uint8List.fromList([0xf9, 0x3c, 0x00])), 1.0);
    expect(Cbor.decode(Uint8List.fromList([0xfa, 0x3f, 0xc0, 0, 0])), 1.5);
  });

  test('rejects truncated and trailing bytes', () {
    expect(
      () => Cbor.decode(Uint8List.fromList([0x62, 0x61])),
      throwsFormatException,
    );
    expect(
      () => Cbor.decode(Uint8List.fromList([0x01, 0x02])),
      throwsFormatException,
    );
  });
}
