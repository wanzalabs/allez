import 'dart:io' show Platform;

import 'package:allez/src/util/logger.dart';
import 'package:flutter/services.dart';

/// Keeps the camera and microphone working while the app is in the
/// background, through the plugin's Android foreground service.
/// Driven by `LiveRoom`: [update] whenever what we publish changes,
/// [stop] when the room closes.
final class BackgroundPublishing {
  /// Creates the driver; [channel] and [android] are for tests.
  BackgroundPublishing({
    required this.title,
    required this.text,
    this.enabled = true,
    MethodChannel? channel,
    bool? android,
  }) : _channel = channel ?? const MethodChannel('allez/background'),
       _android = android ?? Platform.isAndroid;

  /// The notification's title and text.
  final String title;

  /// The notification's text.
  final String text;

  /// Off: the app runs its own service, or doesn't want one.
  final bool enabled;

  final MethodChannel _channel;
  final bool _android;
  ({bool camera, bool microphone})? _running;

  /// Whether the service is running.
  bool get running => _running != null;

  /// We now publish [camera] and/or [microphone]: start the service with
  /// those types (it must start while the app is visible), restart it if
  /// they changed, or stop it if neither.
  Future<void> update({required bool camera, required bool microphone}) async {
    if (!enabled || !_android) return;
    if (!camera && !microphone) return stop();
    final want = (camera: camera, microphone: microphone);
    if (_running == want) return;
    try {
      await _channel.invokeMethod<void>('start', {
        'camera': camera,
        'microphone': microphone,
        'title': title,
        'text': text,
      });
      _running = want;
    } on PlatformException catch (e) {
      Log.w('background publishing unavailable', e);
    } on MissingPluginException {
      // Not built as a plugin (tests, unsupported platforms).
    }
  }

  /// Stop the service (the room closed, or nothing is published).
  Future<void> stop() async {
    if (_running == null) return;
    _running = null;
    try {
      await _channel.invokeMethod<void>('stop');
    } on PlatformException catch (e) {
      Log.w('stopping background publishing failed', e);
    } on MissingPluginException {
      // As above.
    }
  }
}
