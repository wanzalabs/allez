import 'dart:async';

import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/live_preview.dart';
import 'package:allez/src/api/orientation_reporter.dart';
import 'package:allez/src/api/publication.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/core/room_event.dart';
import 'package:allez/src/media/capture.dart';
import 'package:allez/src/media/devices.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/signaling/signal_client.dart';
import 'package:allez/src/util/logger.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// You, in the room: publish camera and microphone.
final class LocalParticipant {
  /// Created by `LiveRoom`; not constructed directly.
  LocalParticipant(
    this._media,
    this._capture,
    this._capabilities,
    this._signal,
    this._tracks, {
    bool simulcast = true,
  }) : _simulcast = simulcast;

  /// Whether cameras are sent in three layers.
  final bool _simulcast;

  /// The room's tracks as the server reports them.
  final Map<String, LiveTrack> Function() _tracks;

  /// The current media engine (replaced on every reconnect).
  final MediaEngine? Function() _media;

  /// The current connection, if any.
  final SignalClient? Function() _signal;
  final CaptureService _capture;
  final Set<String> Function() _capabilities;
  final _camera = ValueNotifier<MediaStream?>(null);
  CameraOptions _cameraOptions = const CameraOptions();
  late final _orientation = OrientationReporter(
    _capture,
    _signal,
    () => _published('camera'),
  );
  Future<void> _switching = Future.value();
  final _publications = <Publication>[];
  final _sources = ValueNotifier<Set<String>>(const {});

  /// What we publish: `camera`, `microphone`, `screen`. Background
  /// publishing follows it.
  ValueListenable<Set<String>> get publishedSources => _sources;

  Publication? _published(String source) =>
      _publications.where((p) => p.source == source).firstOrNull;

  void _syncSources() =>
      _sources.value = {for (final p in _publications) p.source};

  /// Local camera stream for self-preview (null until published).
  ValueListenable<MediaStream?> get camera => _camera;

  /// Whether [camera] is the front (selfie) camera. People expect to see
  /// themselves mirrored there, but not what a back camera shows.
  bool get cameraFacesFront => _cameraOptions.frontFacing;

  /// Server track ids we currently publish.
  List<String> get publishedTrackIds =>
      List.unmodifiable(_publications.map((p) => p.trackId));

  /// Whether a published camera is switched on.
  bool get cameraEnabled => _isOn('camera');

  /// Whether a published microphone is switched on.
  bool get microphoneEnabled => _isOn('microphone');

  bool _isOn(String source) =>
      _publications.any((p) => p.source == source && !p.paused);

  /// Change your own name, metadata or both; everyone gets
  /// [ParticipantUpdated]. [meta] replaces all of it. Needs `self:update` in
  /// your token's `caps`, or it throws [ServerException] (`forbidden`).
  Future<void> updateSelf({String? name, Map<String, dynamic>? meta}) async {
    final signal = _signal() ?? (throw const NotConnectedException());
    await signal.request<wire.Empty>(wire.MessageTypes.participantUpdate, {
      'name': ?name,
      'meta': ?meta,
    });
  }

  /// Switch the published camera off (keeps the capture open, sends
  /// nothing) or back on. Switching on asks the server first: while a
  /// moderator holds a mute it throws [ServerException] (reason
  /// `muted_by_moderator`).
  Future<void> setCameraEnabled({required bool enabled}) =>
      _setEnabled('camera', enabled: enabled);

  /// Like [setCameraEnabled], for the microphone.
  Future<void> setMicrophoneEnabled({required bool enabled}) =>
      _setEnabled('microphone', enabled: enabled);

  Future<void> _setEnabled(String source, {required bool enabled}) async {
    final signal = _signal() ?? (throw const NotConnectedException());
    for (final p
        in _publications
            .where((p) => p.source == source && p.paused == enabled)
            .toList()) {
      if (enabled) {
        // Server first: it refuses while a moderator holds the mute.
        await signal.request<wire.Empty>(wire.MessageTypes.mediaResume, {
          'track_id': p.trackId,
        });
        p.paused = false;
        await _media()?.setPaused(p.trackId, paused: false);
      } else {
        // Local first: stop sending at once.
        p.paused = true;
        await _media()?.setPaused(p.trackId, paused: true);
        await signal.request<wire.Empty>(wire.MessageTypes.mediaPause, {
          'track_id': p.trackId,
        });
      }
    }
  }

  /// A moderator muted our [kind] (the server already stopped forwarding):
  /// stop sending too, to save uplink.
  Future<void> onMuted(LiveTrackKind kind) async {
    for (final p
        in _publications.where((p) => p.isKind(kind) && !p.paused).toList()) {
      p.paused = true;
      await _media()?.setPaused(p.trackId, paused: true);
    }
  }

  /// Adopt server-side pauses of our tracks we weren't told about directly:
  /// a mute that arrived in a resume diff, or a track the server started
  /// paused because we are muted. Only pauses are adopted; switching back
  /// on is always ours ([setCameraEnabled]), so a local switch-off racing
  /// its server echo can't be undone here.
  Future<void> syncPaused() async {
    final tracks = _tracks();
    for (final p in _publications.toList()) {
      if (p.paused || !(tracks[p.trackId]?.paused ?? false)) continue;
      Log.i('${p.source} paused by the server');
      p.paused = true;
      await _media()?.setPaused(p.trackId, paused: true);
    }
  }

  /// The latest `media.send_layers` per track id. Kept because it can
  /// arrive before our publish call returns.
  final _sendLayers = <String, int>{};

  /// The server says the highest layer of [trackId] anyone wants: send
  /// only layers up to [maxLayer].
  Future<void> applySendLayers(String trackId, int maxLayer) async {
    _sendLayers[trackId] = maxLayer;
    Log.i('sending layers up to r$maxLayer of $trackId');
    await _media()?.setMaxSendLayer(trackId, maxLayer);
  }

  Future<void> _applyPendingLayers(String trackId) async {
    final maxLayer = _sendLayers[trackId];
    if (maxLayer != null) await _media()?.setMaxSendLayer(trackId, maxLayer);
  }

  /// What we send for each layer of our track [trackId] (diagnostics).
  Future<List<OutboundLayer>> outboundLayers(String trackId) async =>
      await _media()?.outboundLayers(trackId) ?? const [];

  /// Whether the server lets us publish video.
  bool get canPublishVideo => _capabilities().contains('publish:video');

  MediaEngine get _engine =>
      _media() ?? (throw const NotConnectedException('media not ready'));

  /// Open the camera and publish it. Returns the server track id.
  Future<String> publishCamera([
    CameraOptions options = const CameraOptions(),
  ]) async {
    if (!canPublishVideo) {
      throw const MediaDeviceException(
        'this participant may not publish video',
      );
    }
    return _publishCamera(await _capture.openCamera(options), options);
  }

  Future<String> _publishCamera(
    MediaStream stream,
    CameraOptions options,
  ) async {
    final track = stream.getVideoTracks().first;
    try {
      final id = await _engine.publish(
        track,
        stream,
        source: 'camera',
        simulcast: _simulcast,
      );
      _publications.add(Publication(track, stream, 'camera', id));
      _syncSources();
      _cameraOptions = options;
      _camera.value = stream;
      _orientation.watch(stream);
      await syncPaused(); // its track.published may already say paused
      await _applyPendingLayers(id);
      return id;
    } on Object {
      await stream.dispose();
      rethrow;
    }
  }

  /// Open the microphone and publish it. Returns the server track id.
  Future<String> publishMicrophone() async =>
      _publishMicrophone(await _capture.openMicrophone());

  Future<String> _publishMicrophone(MediaStream stream) async {
    final track = stream.getAudioTracks().first;
    try {
      final id = await _engine.publish(track, stream, source: 'microphone');
      _publications.add(Publication(track, stream, 'microphone', id));
      _syncSources();
      await syncPaused();
      return id;
    } on Object {
      await stream.dispose();
      rethrow;
    }
  }

  /// Publish what is on in [preview], without opening it again, and close
  /// the preview. What is off there isn't published.
  Future<void> publishPreview(LivePreview preview) async {
    if (!canPublishVideo && preview.camera.value != null) {
      throw const MediaDeviceException(
        'this participant may not publish video',
      );
    }
    if (_media() == null) {
      throw const NotConnectedException('media not ready'); // Preview kept.
    }
    final (:camera, :microphone, :options) = await preview.take();
    try {
      if (camera != null) await _publishCamera(camera, options);
    } on Object {
      await microphone?.dispose();
      rethrow;
    }
    if (microphone != null) await _publishMicrophone(microphone);
  }

  /// Film with the camera [to], or with the one on the other side of the
  /// phone. Viewers keep the same track. If the new camera can't be opened
  /// the old one goes on, and this throws [MediaDeviceException].
  Future<void> switchCamera([LiveCamera? to]) {
    // One at a time: people tap fast, and a camera opens slowly.
    final done = _switching.then((_) => _switchCamera(to));
    _switching = done.catchError((_) {});
    return done;
  }

  Future<void> _switchCamera(LiveCamera? to) async {
    final p = _published('camera');
    if (p == null) {
      throw const MediaDeviceException('the camera is not published');
    }
    final old = p.stream;
    final SwitchedCamera switched;
    try {
      switched = await _capture.switchCamera(
        old,
        from: _cameraOptions,
        to: to == null ? _cameraOptions.flipped : _cameraOptions.use(to),
      );
    } on Object {
      // Neither camera opens any more: there is nothing left to send.
      await stopCamera();
      rethrow;
    }
    final track = switched.stream.getVideoTracks().first;
    if (!_publications.contains(p)) {
      // Stopped meanwhile (demoted, kicked, left).
      await track.stop();
      await switched.stream.dispose();
      return;
    }
    p
      ..stream = switched.stream
      ..track = track;
    _cameraOptions = switched.options;
    _camera.value = switched.stream;
    _orientation.watch(switched.stream);
    await _media()?.replaceTrack(p.trackId, track, paused: p.paused);
    await old.dispose();
    if (switched.error case final e?) throw e;
  }

  /// Record from [microphone] from now on, for example a headset.
  Future<void> selectMicrophone(LiveMicrophone microphone) =>
      _capture.selectMicrophone(microphone);

  /// Stop publishing the camera and release it. Viewers see the track
  /// disappear (unlike [setCameraEnabled], which keeps the track and the
  /// capture). Does nothing if the camera isn't published.
  Future<void> stopCamera() => _unpublishSource('camera');

  /// Stop publishing the microphone and release it.
  Future<void> stopMicrophone() => _unpublishSource('microphone');

  Future<void> _unpublishSource(String source) async {
    for (final p in _publications.where((p) => p.source == source).toList()) {
      final signal = _signal();
      if (signal != null) {
        try {
          await signal.request<wire.Empty>(wire.MessageTypes.mediaUnpublish, {
            'track_id': p.trackId,
          });
        } on AllezException catch (e) {
          // The track may already be gone (e.g. we were reconnecting); the
          // server drops it with our connection anyway.
          Log.w('unpublishing $source on the server failed', e);
        }
      }
      await _release(p);
    }
  }

  /// Publish every local capture again on [engine] (after a reconnect).
  /// Capture keeps running throughout; only the server side is renewed.
  Future<void> republish(MediaEngine engine) async {
    for (final p in _publications) {
      try {
        _sendLayers.remove(p.trackId);
        final landscape = p.source == 'camera' ? _orientation.landscape : null;
        final sent = p.track;
        final id = await engine.publish(
          sent,
          p.stream,
          source: p.source,
          paused: p.paused,
          simulcast: _simulcast,
          landscape: landscape,
        );
        p
          ..trackId = id
          ..sentLandscape = landscape;
        if (p.track != sent) {
          // The camera was switched meanwhile.
          await engine.replaceTrack(p.trackId, p.track, paused: p.paused);
        }
        if (p.source == 'camera') _orientation.report(); // turned meanwhile
        await _applyPendingLayers(p.trackId);
      } on AllezException catch (e) {
        Log.w('republishing ${p.source} failed', e);
      }
    }
    await syncPaused(); // e.g. muted while we were away
  }

  /// Stop the given published tracks: close them locally and release the
  /// capture. Used when the server says so (`media.stop`, e.g. demotion).
  Future<void> stop(Iterable<String> trackIds) async {
    final ids = trackIds.toSet();
    for (final p
        in _publications.where((p) => ids.contains(p.trackId)).toList()) {
      await _release(p);
    }
  }

  /// Stop publications the current [capabilities] no longer allow (e.g. we
  /// were demoted while offline and missed `media.stop`).
  Future<void> enforce(Set<String> capabilities) async {
    bool allowed(Publication p) => switch (p.source) {
      'microphone' => capabilities.contains('publish:audio'),
      'screen' => capabilities.contains('publish:screen'),
      _ => capabilities.contains('publish:video'),
    };
    for (final p in _publications.where((p) => !allowed(p)).toList()) {
      Log.i('stopping ${p.source}: no longer allowed');
      await _release(p);
    }
  }

  Future<void> _release(Publication p) async {
    _publications.remove(p);
    _syncSources();
    _sendLayers.remove(p.trackId);
    await _media()?.unpublish(p.trackId);
    await p.track.stop();
    if (p.source == 'camera') {
      _camera.value = null;
      _orientation.stop();
    }
    await p.stream.dispose();
  }

  /// Stop every capture (the room closed for good: kicked, ended, or
  /// the reconnect gave up). Nothing keeps the camera or microphone on.
  Future<void> releaseAll() async {
    _camera.value = null;
    _orientation.stop();
    final all = _publications.toList();
    _publications.clear();
    _syncSources();
    for (final p in all) {
      await p.track.stop();
      await p.stream.dispose();
    }
  }

  /// Release local devices.
  Future<void> dispose() async {
    await releaseAll();
    _camera.dispose();
    _sources.dispose();
  }
}
