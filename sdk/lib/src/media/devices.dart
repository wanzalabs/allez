import 'dart:async';
import 'dart:io' show Platform;

import 'package:allez/src/api/exceptions.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Which way a camera points.
enum LiveCameraFacing {
  /// At the person holding the phone.
  front,

  /// Away from them.
  back,

  /// A camera that isn't part of the phone.
  external,
}

/// A camera of this device.
@immutable
final class LiveCamera {
  /// Creates a camera.
  const LiveCamera({
    required this.id,
    required this.label,
    required this.facing,
  });

  /// The system's id.
  final String id;

  /// A name to show, such as `Back camera`.
  final String label;

  /// Which way it points.
  final LiveCameraFacing facing;

  @override
  bool operator ==(Object other) => other is LiveCamera && other.id == id;

  @override
  int get hashCode => id.hashCode;

  @override
  String toString() => 'LiveCamera($id, $label, ${facing.name})';
}

/// A microphone of this device, or one connected to it.
@immutable
final class LiveMicrophone {
  /// Creates a microphone.
  const LiveMicrophone({required this.id, required this.label});

  /// The system's id.
  final String id;

  /// A name to show, such as `AirPods Pro`.
  final String label;

  @override
  bool operator ==(Object other) => other is LiveMicrophone && other.id == id;

  @override
  int get hashCode => id.hashCode;

  @override
  String toString() => 'LiveMicrophone($id, $label)';
}

/// The cameras and microphones of this device.
abstract final class LiveDevices {
  static StreamController<void>? _changes;

  /// The cameras.
  static Future<List<LiveCamera>> cameras() async =>
      camerasFrom(await androidCameras() ?? await _sources());

  /// The microphones. On iOS, headsets are listed once the microphone has
  /// been opened.
  static Future<List<LiveMicrophone>> microphones() async =>
      microphonesFrom(await _sources());

  /// Something was connected or disconnected: list them again.
  static Stream<void> get changes {
    final controller = _changes ??= StreamController<void>.broadcast();
    navigator.mediaDevices.ondevicechange = (_) => controller.add(null);
    return controller.stream;
  }

  static Future<List<Map<Object?, Object?>>> _sources() async {
    try {
      // Not enumerateDevices: it leaves out which way a camera points.
      // ignore: deprecated_member_use
      final all = await navigator.mediaDevices.getSources();
      return [for (final s in all) (s as Map).cast<Object?, Object?>()];
    } on Object catch (e) {
      throw MediaDeviceException('cannot list devices: $e');
    }
  }
}

/// Android's cameras, with the ids that open them. Null elsewhere.
///
/// The WebRTC plugin gives a camera's position in the list as its id, but
/// opens it by the system's id, and these can differ. On old phones, where
/// our plugin answers null, it opens a camera by its technical name.
@visibleForTesting
Future<List<Map<Object?, Object?>>?> androidCameras({
  bool? android,
  MethodChannel channel = const MethodChannel('allez/devices'),
  Future<List<Map<Object?, Object?>>> Function() sources = LiveDevices._sources,
}) async {
  if (!(android ?? Platform.isAndroid)) return null;
  try {
    final found = await channel.invokeListMethod<Map<Object?, Object?>>(
      'cameras',
    );
    if (found != null) return found;
  } on MissingPluginException {
    return null; // Not built as a plugin (tests).
  }
  return [
    for (final s in await sources())
      if (s['kind'] == 'videoinput') {...s, 'deviceId': s['label']},
  ];
}

/// The cameras among the system's [sources].
List<LiveCamera> camerasFrom(List<Map<Object?, Object?>> sources) {
  final found = [
    for (final s in sources)
      if (s['kind'] == 'videoinput')
        (
          id: '${s['deviceId']}',
          name: '${s['label'] ?? ''}',
          facing: switch (s['facing']) {
            'front' => LiveCameraFacing.front,
            'back' => LiveCameraFacing.back,
            _ => LiveCameraFacing.external,
          },
        ),
  ];
  final seen = <LiveCameraFacing, int>{};
  return [
    for (final c in found)
      LiveCamera(
        id: c.id,
        facing: c.facing,
        label: _isTechnical(c.name)
            ? _plainName(
                c.facing,
                seen.update(c.facing, (n) => n + 1, ifAbsent: () => 1),
              )
            : c.name,
      ),
  ];
}

/// Android has no names for cameras: `Camera 0, Facing back, Orientation 90`.
bool _isTechnical(String name) =>
    name.isEmpty || RegExp(r'^Camera \d+, Facing').hasMatch(name);

String _plainName(LiveCameraFacing facing, int nth) {
  final name = switch (facing) {
    LiveCameraFacing.front => 'Front camera',
    LiveCameraFacing.back => 'Back camera',
    LiveCameraFacing.external => 'Camera',
  };
  return nth == 1 ? name : '$name $nth';
}

/// The microphones among the system's [sources]. Android lists every
/// microphone inside the phone (`Built-in Microphone (bottom)`, `(back)`),
/// between which it chooses by itself: they are one here.
List<LiveMicrophone> microphonesFrom(List<Map<Object?, Object?>> sources) {
  final out = <LiveMicrophone>[];
  for (final s in sources) {
    if (s['kind'] != 'audioinput') continue;
    final name = '${s['label'] ?? ''}';
    final builtIn = name.startsWith('Built-in Microphone');
    final label = builtIn || name.isEmpty ? 'Phone microphone' : name;
    if (builtIn && out.any((m) => m.label == label)) continue;
    out.add(LiveMicrophone(id: '${s['deviceId']}', label: label));
  }
  return out;
}
