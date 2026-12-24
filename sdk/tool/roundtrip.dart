// Decodes every valid example in protocol/examples/v0 with the generated Dart
// types, re-encodes it, and checks the JSON is unchanged.
//
//   dart run tool/roundtrip.dart      (from sdk/)
// Dev tool, not SDK code: printing and plain throws are fine here.
// ignore_for_file: avoid_print, only_throw_errors, avoid_catches_without_on_clauses, avoid_function_literals_in_foreach_calls, lines_longer_than_80_chars
import 'dart:convert';
import 'dart:io';

import 'package:allez/src/protocol/generated/protocol.dart';

const _eq = DeepCollectionEquality();

void main() {
  final dir = Directory('../protocol/examples/v0');
  final files =
      dir
          .listSync()
          .whereType<File>()
          .where((f) => f.path.endsWith('.json'))
          .toList()
        ..sort((a, b) => a.path.compareTo(b.path));
  var checked = 0;
  final failures = <String>[];

  for (final file in files) {
    final examples = jsonDecode(file.readAsStringSync()) as List;
    for (final raw in examples) {
      final example = raw as Map<String, dynamic>;
      if (example['expect'] == 'invalid') continue;
      final label = '${file.uri.pathSegments.last} (${example['name']})';
      try {
        final (decoder, input) = _pick(example);
        final decoded = decoder(input);
        final output = jsonDecode(jsonEncode((decoded as dynamic).toJson()));
        if (!_eq.equals(output, input)) {
          failures.add(
            '$label\n    in : ${jsonEncode(input)}\n    out: ${jsonEncode(output)}',
          );
        }
        checked++;
      } catch (e) {
        failures.add('$label: $e');
      }
    }
  }

  if (failures.isNotEmpty) {
    stderr.writeln('FAIL (${failures.length})');
    failures.forEach((f) => stderr.writeln('  - $f'));
    exit(1);
  }
  print('OK: $checked examples round-trip through the generated Dart types');
}

(Object Function(Map<String, dynamic>), Map<String, dynamic>) _pick(
  Map<String, dynamic> example,
) {
  if (example.containsKey('def')) {
    final decoder =
        definitionDecoders[example['def']] ??
        (throw 'no Dart decoder for ${example['def']}');
    return (decoder, example['value'] as Map<String, dynamic>);
  }
  final env = example['envelope'] as Map<String, dynamic>;
  // The envelope itself must round-trip too.
  final envOut = jsonDecode(jsonEncode(Envelope.fromJson(env).toJson()));
  if (!_eq.equals(envOut, env)) throw 'envelope changed: ${jsonEncode(envOut)}';

  final t = env['t'] as String;
  final d = env['d'] as Map<String, dynamic>;
  final decoder = switch (t) {
    'error' => ErrorPayload.fromJson,
    'ok' || 'pong' => resultDecoders[example['reply_to_t']],
    _ => serverMessageDecoders[t] ?? clientMessageDecoders[t],
  };
  if (decoder == null) throw 'no decoder for $t';
  return (decoder, d);
}

/// Minimal structural equality for decoded JSON (maps, lists, scalars; 24 == 24.0).
class DeepCollectionEquality {
  const DeepCollectionEquality();

  bool equals(Object? a, Object? b) {
    if (a is Map && b is Map) {
      return a.length == b.length &&
          a.keys.every((k) => b.containsKey(k) && equals(a[k], b[k]));
    }
    if (a is List && b is List) {
      if (a.length != b.length) return false;
      for (var i = 0; i < a.length; i++) {
        if (!equals(a[i], b[i])) return false;
      }
      return true;
    }
    return a == b;
  }
}
