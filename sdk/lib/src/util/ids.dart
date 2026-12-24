import 'dart:math';

final _random = Random.secure();

/// A random 128-bit hex id (device ids, client message ids).
String randomId() =>
    List.generate(32, (_) => _random.nextInt(16).toRadixString(16)).join();
