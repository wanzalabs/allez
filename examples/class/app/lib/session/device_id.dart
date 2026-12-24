import 'dart:math';

import 'package:shared_preferences/shared_preferences.dart';

/// A name for this phone that stays the same. With it, someone whose app
/// closed in the middle of a class gets back in at once.
Future<String> deviceId() async {
  const key = 'device_id';
  final stored = SharedPreferencesAsync();
  final known = await stored.getString(key);
  if (known != null) return known;
  final random = Random.secure();
  final made = [
    for (var i = 0; i < 16; i++)
      random.nextInt(256).toRadixString(16).padLeft(2, '0'),
  ].join();
  await stored.setString(key, made);
  return made;
}
