import 'dart:convert';
import 'dart:typed_data';

/// A small CBOR (RFC 8949) codec for data samples: integers,
/// doubles, strings, bytes, booleans, null, lists and maps. No tags,
/// no indefinite lengths. Integers are limited to the 64-bit range Dart
/// has on native platforms.
abstract final class Cbor {
  /// Encode [value].
  static Uint8List encode(Object? value) {
    final out = BytesBuilder(copy: false);
    _write(out, value);
    return out.takeBytes();
  }

  /// Decode one CBOR item.
  static Object? decode(Uint8List bytes) {
    final r = _Reader(bytes);
    final v = r.read();
    if (r.pos != bytes.length) {
      throw const FormatException('CBOR: trailing bytes');
    }
    return v;
  }

  static void _head(BytesBuilder out, int major, int n) {
    final m = major << 5;
    if (n < 24) {
      out.addByte(m | n);
    } else if (n < 0x100) {
      out
        ..addByte(m | 24)
        ..addByte(n);
    } else if (n < 0x10000) {
      out
        ..addByte(m | 25)
        ..add((ByteData(2)..setUint16(0, n)).buffer.asUint8List());
    } else if (n < 0x100000000) {
      out
        ..addByte(m | 26)
        ..add((ByteData(4)..setUint32(0, n)).buffer.asUint8List());
    } else {
      out
        ..addByte(m | 27)
        ..add((ByteData(8)..setUint64(0, n)).buffer.asUint8List());
    }
  }

  static void _write(BytesBuilder out, Object? v) {
    switch (v) {
      case null:
        out.addByte(0xf6);
      case final bool b:
        out.addByte(b ? 0xf5 : 0xf4);
      case final int i when i >= 0:
        _head(out, 0, i);
      case final int i:
        _head(out, 1, -1 - i);
      case final double d:
        out
          ..addByte(0xfb)
          ..add((ByteData(8)..setFloat64(0, d)).buffer.asUint8List());
      case final String s:
        final b = utf8.encode(s);
        _head(out, 3, b.length);
        out.add(b);
      case final Uint8List b:
        _head(out, 2, b.length);
        out.add(b);
      case final List<Object?> l:
        _head(out, 4, l.length);
        for (final e in l) {
          _write(out, e);
        }
      case final Map<Object?, Object?> m:
        _head(out, 5, m.length);
        for (final MapEntry(:key, :value) in m.entries) {
          _write(out, key);
          _write(out, value);
        }
      default:
        throw ArgumentError.value(v, 'value', 'not CBOR-encodable');
    }
  }
}

final class _Reader {
  _Reader(this.bytes) : data = ByteData.sublistView(bytes);

  final Uint8List bytes;
  final ByteData data;
  int pos = 0;

  int _need(int n) {
    if (pos + n > bytes.length) throw const FormatException('CBOR: truncated');
    final at = pos;
    pos += n;
    return at;
  }

  int _arg(int info) => switch (info) {
    < 24 => info,
    24 => bytes[_need(1)],
    25 => data.getUint16(_need(2)),
    26 => data.getUint32(_need(4)),
    27 => data.getUint64(_need(8)),
    _ => throw FormatException('CBOR: unsupported length $info'),
  };

  Object? read() {
    final b = bytes[_need(1)];
    final major = b >> 5;
    final info = b & 0x1f;
    switch (major) {
      case 0:
        return _arg(info);
      case 1:
        return -1 - _arg(info);
      case 2:
        final n = _arg(info);
        return Uint8List.fromList(bytes.sublist(_need(n), pos));
      case 3:
        final n = _arg(info);
        return utf8.decode(bytes.sublist(_need(n), pos));
      case 4:
        final n = _arg(info);
        return [for (var i = 0; i < n; i++) read()];
      case 5:
        final n = _arg(info);
        final m = <Object?, Object?>{};
        for (var i = 0; i < n; i++) {
          final k = read();
          m[k] = read();
        }
        return m;
      case 7:
        return switch (info) {
          20 => false,
          21 => true,
          22 || 23 => null,
          25 => _half(data.getUint16(_need(2))),
          26 => data.getFloat32(_need(4)),
          27 => data.getFloat64(_need(8)),
          _ => throw FormatException('CBOR: simple value $info'),
        };
      default:
        throw FormatException('CBOR: major type $major');
    }
  }

  static double _half(int h) {
    final exp = (h >> 10) & 0x1f;
    final mant = h & 0x3ff;
    final sign = (h & 0x8000) != 0 ? -1.0 : 1.0;
    if (exp == 0) return sign * mant * 5.960464477539063e-8; // 2^-24
    if (exp == 31) return mant == 0 ? sign * double.infinity : double.nan;
    return sign * (1 + mant / 1024) * _pow2(exp - 15);
  }

  static double _pow2(int e) {
    var r = 1.0;
    for (var i = 0; i < e.abs(); i++) {
      r *= 2;
    }
    return e < 0 ? 1 / r : r;
  }
}
