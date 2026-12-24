import 'package:flutter/foundation.dart';

/// How the example shows remote video (driven by the visibility script).
enum TileMode {
  /// Full width.
  full,

  /// A small thumbnail (about 160×90 physical pixels).
  small,

  /// Not shown (kept mounted, via `Visibility(maintainState: true)`).
  hidden,
}

/// The current tile mode.
final tileMode = ValueNotifier<TileMode>(TileMode.full);
