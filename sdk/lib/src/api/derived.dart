import 'package:allez/src/core/models.dart';
import 'package:flutter/foundation.dart';

/// A listenable view of one part of the room state. Notifies only when that
/// part changes (by identity: the reducer never mutates in place).
final class DerivedListenable<T> extends ChangeNotifier
    implements ValueListenable<T> {
  /// Creates the view.
  DerivedListenable(this._source, this._select)
    : _last = _select(_source.value) {
    _source.addListener(_onSource);
  }

  final ValueListenable<RoomState> _source;
  final T Function(RoomState) _select;
  T _last;

  void _onSource() {
    final next = _select(_source.value);
    if (!identical(next, _last)) {
      _last = next;
      notifyListeners();
    }
  }

  @override
  T get value => _last;

  @override
  void dispose() {
    _source.removeListener(_onSource);
    super.dispose();
  }
}
