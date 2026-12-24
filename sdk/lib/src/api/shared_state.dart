import 'dart:async';

import 'package:allez/src/api/derived.dart';
import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/core/collab_models.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:flutter/foundation.dart';

/// Shared room state: typed keys every participant sees, with revisions
/// for safe concurrent updates.
///
/// ```dart
/// room.shared.values.addListener(...);
/// await room.shared.update(
///   'agenda',
///   (old) => {'step': ((old as Map?)?['step'] as int? ?? 0) + 1},
/// );
/// ```
final class SharedState {
  /// Created by `LiveRoom`.
  SharedState(this._port);

  final RoomPort _port;
  late final DerivedListenable<Map<String, LiveStateEntry>> _values =
      DerivedListenable(_port.state, (s) => s.shared);

  /// All keys, kept up to date.
  ValueListenable<Map<String, LiveStateEntry>> get values => _values;

  /// Current value of [key], if any.
  LiveStateEntry? operator [](String key) => _port.state.value.shared[key];

  /// Write [value] (any JSON value except null). To update an existing
  /// key, pass its current [ifRevision]; omit it to create a new key.
  /// Returns the room revision after the write. Throws
  /// [ServerException] with `conflict` if the key changed meanwhile.
  Future<int> set(String key, Object value, {int? ifRevision}) async {
    final reply = await _signal().request<wire.StateWriteResult>(
      wire.MessageTypes.stateSet,
      {'key': key, 'value': value, 'if_rev': ?ifRevision},
    );
    return reply.rev;
  }

  /// Read-modify-write with automatic retry on conflicts.
  /// [change] receives the current value (null if the key doesn't exist).
  Future<int> update(
    String key,
    Object Function(Object? current) change, {
    int maxAttempts = 5,
  }) async {
    for (var attempt = 1; ; attempt++) {
      final current = this[key];
      try {
        return await set(
          key,
          change(current?.value),
          ifRevision: current?.revision ?? 0,
        );
      } on ServerException catch (e) {
        if (e.code != wire.ErrorCode.conflict || attempt >= maxAttempts) {
          rethrow;
        }
        // The error carries no revision: wait for the newer value to arrive.
        await _changed(key, from: current?.revision);
      }
    }
  }

  /// Delete [key] (optionally only if it is still at [ifRevision]).
  Future<void> delete(String key, {int? ifRevision}) async {
    await _signal().request<wire.StateWriteResult>(
      wire.MessageTypes.stateDelete,
      {'key': key, 'if_rev': ?ifRevision},
    );
  }

  Future<void> _changed(String key, {required int? from}) async {
    if (this[key]?.revision != from) return;
    final done = Completer<void>();
    void listener() {
      if (this[key]?.revision != from && !done.isCompleted) done.complete();
    }

    _port.state.addListener(listener);
    try {
      await done.future.timeout(const Duration(seconds: 2), onTimeout: () {});
    } finally {
      _port.state.removeListener(listener);
    }
  }

  SignalClient _signal() =>
      _port.signal ?? (throw const NotConnectedException());
}
