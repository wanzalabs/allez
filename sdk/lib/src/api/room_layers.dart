import 'dart:async';

import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/util/logger.dart';
import 'package:flutter/widgets.dart';

/// How much a track matters when bandwidth is short.
enum LivePriority {
  /// Gets bandwidth last.
  low,

  /// The default.
  normal,

  /// Gets bandwidth first (e.g. a pinned speaker).
  high,
}

/// One rendered view of a track, as `RemoteVideoView` reports it.
final class LayerView {
  LayerView._(this._layers, this._key);

  final RoomLayers _layers;
  final String _key;
  bool _visible = false;
  int _width = 0;
  int _height = 0;
  bool _disposed = false;

  /// The view's visibility or size (physical pixels) changed.
  void update({
    required bool visible,
    required int width,
    required int height,
  }) {
    if (_disposed) return;
    if (_visible == visible && _width == width && _height == height) return;
    _visible = visible;
    _width = width;
    _height = height;
    _layers._viewsChanged(_key);
  }

  /// The view is gone.
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _layers._views[_key]?.remove(this);
    _layers._viewsChanged(_key);
  }
}

/// What a viewer asked for, per publisher and source.
final class _Prefs {
  LiveLayer? cap;
  LivePriority priority = LivePriority.normal;

  /// Null until visibility is first reported.
  bool? visible;
  (int, int)? size;
}

/// Simulcast and visibility on the viewing side: what
/// you ask for per track. What you actually get is reported by
/// `SubscriptionLayerChanged`.
///
/// Everything here is keyed by publisher and source, not track id: a
/// publisher that reconnects republishes under a new id, and the settings
/// follow. They are applied on every (re)subscribe.
final class RoomLayers {
  /// Created by `LiveRoom`.
  RoomLayers(this._port, this._consumerOf);

  final RoomPort _port;
  final String? Function(String trackId) _consumerOf;
  final _prefs = <String, _Prefs>{};
  final _views = <String, Set<LayerView>>{};
  final _debounce = <String, Timer>{};
  bool _background = false;
  AppLifecycleListener? _lifecycle;

  /// How long view changes settle before they are reported.
  static const viewDebounce = Duration(milliseconds: 300);

  static String _keyOf(LiveTrack t) => '${t.ownerId}/${t.source}';

  LiveTrack? _track(String trackId) => _port.state.value.tracks[trackId];

  String _key(String trackId) {
    final track = _track(trackId);
    if (track == null) {
      throw ArgumentError.value(trackId, 'trackId', 'no such track');
    }
    return _keyOf(track);
  }

  _Prefs _prefsOf(String trackId) =>
      _prefs.putIfAbsent(_key(trackId), _Prefs.new);

  /// The current track id of a publisher and source, if any.
  String? _trackOfKey(String key) => _port.state.value.tracks.values
      .where((t) => _keyOf(t) == key)
      .map((t) => t.id)
      .firstOrNull;

  /// Receive at most [layer] of [trackId] (null = no cap).
  Future<void> setMax(String trackId, LiveLayer? layer) async {
    _prefsOf(trackId).cap = layer;
    await _sendPreference(trackId);
  }

  /// The cap set for [trackId]'s publisher and source, if any.
  LiveLayer? maxOf(String trackId) {
    final track = _track(trackId);
    return track == null ? null : _prefs[_keyOf(track)]?.cap;
  }

  /// The priority set for [trackId]'s publisher and source (normal if
  /// none).
  LivePriority priorityOf(String trackId) {
    final track = _track(trackId);
    return (track == null ? null : _prefs[_keyOf(track)]?.priority) ??
        LivePriority.normal;
  }

  /// How much [trackId] matters when bandwidth is short.
  Future<void> setPriority(String trackId, LivePriority priority) async {
    _prefsOf(trackId).priority = priority;
    await _sendPreference(trackId);
  }

  /// Report how [trackId] is shown: hidden tiles get no video, and the
  /// size (physical pixels) picks the quality. `RemoteVideoView` does this
  /// for you; use this for custom rendering.
  Future<void> setVisibility(
    String trackId, {
    required bool visible,
    ({int width, int height})? size,
  }) async {
    _ensureLifecycle();
    final prefs = _prefsOf(trackId)..visible = visible;
    if (size != null) prefs.size = (size.width, size.height);
    await _sendVisibility(trackId);
  }

  /// Register a rendered view of [trackId] (used by `RemoteVideoView`).
  LayerView attachView(String trackId) {
    _ensureLifecycle();
    final key = _key(trackId);
    final view = LayerView._(this, key);
    _views.putIfAbsent(key, () => {}).add(view);
    return view;
  }

  /// The app went to the background or came back: hide or restore every
  /// track whose visibility we report.
  @visibleForTesting
  void setBackground({required bool background}) {
    if (background == _background) return;
    _background = background;
    for (final entry in _prefs.entries) {
      if (entry.value.visible == null) continue;
      final trackId = _trackOfKey(entry.key);
      if (trackId != null) _quietly(() => _sendVisibility(trackId));
    }
  }

  void _ensureLifecycle() =>
      _lifecycle ??= AppLifecycleListener(onStateChange: _onLifecycle);

  void _onLifecycle(AppLifecycleState state) => setBackground(
    background:
        state == AppLifecycleState.paused || state == AppLifecycleState.hidden,
  );

  /// Merge a track's views (visible if any is; largest size), debounced.
  void _viewsChanged(String key) {
    _debounce[key]?.cancel();
    _debounce[key] = Timer(viewDebounce, () {
      _debounce.remove(key);
      final shown = (_views[key] ?? const <LayerView>{}).where(
        (v) => !v._disposed && v._visible && v._width > 0 && v._height > 0,
      );
      final prefs = _prefs.putIfAbsent(key, _Prefs.new);
      final trackId = _trackOfKey(key);
      if (shown.isEmpty && trackId == null) {
        // The track itself went away (its views with it): forget, so a
        // republished track doesn't start out reported hidden.
        prefs
          ..visible = null
          ..size = null;
        return;
      }
      if (shown.isEmpty) {
        // First report only after a real layout; afterwards, hidden.
        if (prefs.visible == null) return;
        prefs.visible = false;
      } else {
        prefs
          ..visible = true
          ..size = (
            shown.map((v) => v._width).reduce((a, b) => a > b ? a : b),
            shown.map((v) => v._height).reduce((a, b) => a > b ? a : b),
          );
      }
      if (trackId != null) _quietly(() => _sendVisibility(trackId));
    });
  }

  /// After (re)subscribing to [trackId]: apply its settings, if any.
  /// Never throws: failures are logged (the next change resends).
  Future<void> reapply(String trackId) async {
    final track = _track(trackId);
    final prefs = track == null ? null : _prefs[_keyOf(track)];
    if (prefs == null) return;
    try {
      if (prefs.cap != null || prefs.priority != LivePriority.normal) {
        await _sendPreference(trackId);
      }
      if (prefs.visible != null) await _sendVisibility(trackId);
    } on AllezException catch (e) {
      Log.w('reapplying layer settings for $trackId failed', e);
    }
  }

  /// Background sends (views, lifecycle): log failures, never throw into
  /// the app. The public setters do throw.
  void _quietly(Future<void> Function() send) => unawaited(
    send().catchError(
      (Object e) => Log.w('layer report failed', e),
      test: (e) => e is AllezException,
    ),
  );

  /// Cap and priority always travel together: each `set_preference`
  /// replaces the whole preference on the server.
  Future<void> _sendPreference(String trackId) {
    final prefs = _prefsOf(trackId);
    return _send(
      trackId,
      wire.MessageTypes.mediaSetPreference,
      (consumer) => {
        'consumer_id': consumer,
        if (prefs.cap != null) 'max_layer': prefs.cap!.name,
        'priority': prefs.priority.name,
      },
    );
  }

  Future<void> _sendVisibility(String trackId) {
    final prefs = _prefsOf(trackId);
    return _send(
      trackId,
      wire.MessageTypes.mediaSetVisibility,
      (consumer) => {
        'consumer_id': consumer,
        'visible': (prefs.visible ?? true) && !_background,
        if (prefs.size case (final w, final h)) 'size': {'w': w, 'h': h},
      },
    );
  }

  /// Send if [trackId] is subscribed; once more after a short wait if rate
  /// limited.
  Future<void> _send(
    String trackId,
    String type,
    Map<String, dynamic> Function(String consumerId) payload,
  ) async {
    for (var attempt = 0; attempt < 2; attempt++) {
      final consumer = _consumerOf(trackId);
      final signal = _port.signal;
      if (consumer == null || signal == null) return;
      try {
        await signal.request<wire.Empty>(type, payload(consumer));
        return;
      } on ServerException catch (e) {
        if (e.code != wire.ErrorCode.rateLimited || attempt > 0) rethrow;
        await Future<void>.delayed(const Duration(milliseconds: 500));
      } on NotConnectedException catch (e) {
        Log.w('$type for $trackId: not connected; applied on resubscribe', e);
        return;
      }
    }
  }

  /// Stop listening to the app lifecycle; drop pending reports.
  void dispose() {
    _lifecycle?.dispose();
    for (final t in _debounce.values) {
      t.cancel();
    }
    _debounce.clear();
  }
}
