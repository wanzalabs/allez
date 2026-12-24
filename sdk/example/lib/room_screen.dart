import 'dart:async';

import 'package:flutter/material.dart';
import 'package:allez/allez.dart';
import 'package:allez_example/cohost_script.dart';
import 'package:allez_example/data_demo.dart';
import 'package:allez_example/config.dart';
import 'package:allez_example/devices_script.dart';
import 'package:allez_example/moderation_script.dart';
import 'package:allez_example/simulcast_script.dart';
import 'package:allez_example/tile_mode.dart';
import 'package:allez_example/visibility_script.dart';
import 'package:allez_example/unpublish_script.dart';
import 'package:allez_example/widgets/chat_panel.dart';
import 'package:allez_example/widgets/data_panel.dart';
import 'package:allez_example/saver_script.dart';
import 'package:allez_example/widgets/frames_badge.dart';
import 'package:allez_example/widgets/landscape_viewer.dart';
import 'package:allez_example/widgets/quality_bar.dart';

/// Connects, then publishes (host) or shows remote video (viewer).
class RoomScreen extends StatefulWidget {
  /// Creates the screen.
  const RoomScreen({super.key});

  @override
  State<RoomScreen> createState() => _RoomScreenState();
}

class _RoomScreenState extends State<RoomScreen> {
  LiveRoom? _room;
  String _status = 'connecting…';
  final _frames = <String, int>{};
  Timer? _statsTimer;
  Timer? _autoTimer;
  CohostScript? _script;
  ModerationScript? _moderation;
  UnpublishScript? _unpublish;
  SimulcastScript? _simulcast;
  VisibilityScript? _visibility;
  SaverScript? _saver;
  DevicesScript? _devices;
  DataDemo? _data;
  var _autoCount = 0;

  /// The current layout: stage, grid or list.
  String _layout = ExampleConfig.layout;

  /// Who is pinned to the stage's main tile (null: the host).
  String? _pinned;

  @override
  void initState() {
    super.initState();
    unawaited(_start());
  }

  Future<void> _start() async {
    try {
      final room = await LiveRoom.connect(
        url: Uri.parse(ExampleConfig.url),
        tokenProvider: () async => ExampleConfig.token,
        options: const RoomOptions(forceRelay: ExampleConfig.relay),
      );
      room.events.listen(_onEvent);
      // Device checks read who is talking from the log.
      room.speakers.addListener(() {
        final s = room.speakers.value;
        debugPrint(
          'ALLEZ_SPEAKERS dominant=${s.dominant} '
          'speaking=${(s.speaking.toList()..sort()).join(',')}',
        );
      });
      setState(() {
        _room = room;
        _status = 'joined ${room.state.value.roomId}';
      });
      if (ExampleConfig.script == 'cohost') _script = CohostScript(room);
      if (ExampleConfig.script == 'visibility') {
        _visibility = VisibilityScript(room);
      }
      if (ExampleConfig.script == 'simulcast') {
        _simulcast = SimulcastScript(room);
      }
      if (ExampleConfig.script == 'unpublish') {
        _unpublish = UnpublishScript(room);
      }
      if (ExampleConfig.script == 'saver') _saver = SaverScript(room);
      if (ExampleConfig.data.isNotEmpty) {
        _data = DataDemo(room, ExampleConfig.data);
      }
      if (ExampleConfig.script == 'moderation') {
        _moderation = ModerationScript(room);
      }
      if (ExampleConfig.script == 'devices') {
        // Publishes by itself, from a preview.
        _devices = DevicesScript(room);
      } else if (ExampleConfig.isPublisher) {
        final id = await room.local.publishCamera(
          CameraOptions(frontFacing: ExampleConfig.camera == 'front'),
        );
        if (ExampleConfig.mic) {
          final mic = await room.local.publishMicrophone();
          debugPrint('ALLEZ_SCRIPT published mic track=$mic');
        }
        setState(() => _status = 'publishing camera ($id)');
      }
      _statsTimer = Timer.periodic(const Duration(seconds: 1), (_) => _poll());
      if (ExampleConfig.auto && ExampleConfig.isHost) {
        _autoTimer = Timer.periodic(const Duration(seconds: 5), (_) => _auto());
      }
    } on AllezException catch (e) {
      setState(() => _status = 'error: ${e.message}');
    }
  }

  /// Scripted test traffic: a numbered chat message and a shared counter.
  Future<void> _auto() async {
    final room = _room;
    if (room == null) return;
    final n = ++_autoCount;
    try {
      await room.chat.send('host msg #$n');
      await room.shared.update('tick', (_) => n);
      debugPrint('ALLEZ_AUTO sent n=$n');
    } on AllezException catch (e) {
      debugPrint('ALLEZ_AUTO skipped n=$n (${e.message})');
    }
  }

  void _onEvent(RoomEvent e) {
    // Machine-readable lines for automated checks.
    switch (e) {
      case ChatMessageReceived(:final message):
        debugPrint('ALLEZ_CHAT id=${message.id} text=${message.text}');
      case SharedStateChanged(:final key, :final entry):
        debugPrint('ALLEZ_STATE key=$key value=${entry?.value}');
      default:
    }
    final text = switch (e) {
      ParticipantJoined(:final participant) => '${participant.name} joined',
      ParticipantLeft(:final participant) => '${participant.name} left',
      ParticipantReconnecting(:final participant) =>
        '${participant.name} reconnecting…',
      ParticipantReconnected(:final participant) =>
        '${participant.name} reconnected',
      TrackPublished(:final track) => '${track.ownerId} published',
      TrackUnpublished(:final track) => '${track.ownerId} stopped',
      SharedStateChanged(:final key, :final entry) =>
        'state $key = ${entry?.value}',
      ChatMessageReceived(:final message) =>
        'chat ${message.from}: ${message.text}',
      ChatMessageDeleted(:final messageId) => 'chat deleted $messageId',
      ChatCleared() => 'chat cleared',
      InviteReceived(:final invite) =>
        'invite ${invite.kind.name} from ${invite.from}',
      InviteUpdated(:final status) => 'invite ${status.name}',
      ParticipantUpdated(:final participant) =>
        '${participant.id} is now called ${participant.name}',
      RoleChanged(:final participant) =>
        '${participant.name} is now ${participant.role.name}',
      TrackUpdated(:final track) =>
        '${track.ownerId} ${track.paused ? 'paused' : 'resumed'}',
      MutedByModerator(:final kind, :final by) => '$by muted your ${kind.name}',
      UnmuteAllowed(:final kind) => 'you may unmute ${kind.name}',
      UnmuteAsked(:final kind, :final by) =>
        '$by asks you to unmute ${kind.name}',
      Kicked(:final reason) => 'kicked ${reason ?? ''}',
      RoomEnded() => 'room ended',
      LevelChanged(:final level) => 'quality level ${level.name}',
      SubscriptionLayerChanged(:final trackId, :final layer, :final reason) =>
        'receiving ${layer?.name ?? 'none'} of $trackId ($reason)',
      ConnectionStateChanged(:final state, :final reason) =>
        '${state.name} ${reason ?? ''}',
    };
    debugPrint('ALLEZ_EVENT $text');
    if (mounted) setState(() => _status = text);
  }

  Future<void> _poll() async {
    final room = _room;
    if (room == null) return;
    debugPrint(
      'ALLEZ_CLOCK synced=${room.clock.synced} '
      'offset_ms=${room.clock.offset.inMilliseconds}',
    );
    for (final MapEntry(key: id, value: media)
        in room.subscriptions.value.entries) {
      final v = await room.inboundVideo(id);
      final n = v.frames;
      // Machine-readable line for automated checks (adb logcat / flutter logs).
      debugPrint(
        'ALLEZ_FRAMES track=$id kind=${media.track.kind} decoded=$n '
        'size=${v.width}x${v.height} bytes=${v.bytes} '
        'playout=${v.playoutCaptureMs} '
        'server_now=${room.clock.nowMs()}',
      );
      _frames[id] = n;
    }
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    _statsTimer?.cancel();
    _autoTimer?.cancel();
    unawaited(_script?.dispose());
    unawaited(_moderation?.dispose());
    unawaited(_unpublish?.dispose());
    unawaited(_simulcast?.dispose());
    unawaited(_visibility?.dispose());
    unawaited(_saver?.dispose());
    unawaited(_devices?.dispose());
    unawaited(_data?.dispose());
    unawaited(_room?.disconnect());
    super.dispose();
  }

  /// The video: stage, grid, or the publisher's preview / viewer tiles.
  Widget _video(LiveRoom room) => switch (_layout) {
    'stage' => LiveStage(
      room: room,
      main: _pinned,
      followSpeaker: true,
      onTap: (p) => setState(() => _pinned = p.id),
    ),
    'grid' => LiveGrid(room: room),
    // The host's scene, as recordings and restreams show it.
    'scene' => LiveSceneStage(room: room),
    _ =>
      ExampleConfig.isPublisher
          ? _LocalPreview(room.local)
          : _RemoteGrid(room, _frames),
  };

  @override
  Widget build(BuildContext context) {
    final room = _room;
    // Sideways: full screen video; a tap shows chat and quality.
    if (room != null &&
        MediaQuery.orientationOf(context) == Orientation.landscape) {
      return LandscapeViewer(
        video: _video(room),
        controls: Stack(
          children: [
            Positioned(top: 8, right: 8, child: QualityBar(room)),
            Positioned(
              right: 0,
              top: 64,
              bottom: 0,
              width: 360,
              child: ColoredBox(
                color: const Color(0x99000000),
                child: Align(
                  alignment: Alignment.bottomCenter,
                  child: ChatPanel(room),
                ),
              ),
            ),
          ],
        ),
      );
    }
    return Scaffold(
      appBar: AppBar(
        title: Text(switch (ExampleConfig.role) {
          'host' => 'Host',
          'cohost' => 'Co-host',
          _ => 'Viewer',
        }),
        actions: [
          IconButton(
            tooltip: 'layout',
            icon: Icon(switch (_layout) {
              'stage' => Icons.grid_view,
              'grid' => Icons.live_tv,
              _ => Icons.view_sidebar,
            }),
            // Stage → grid → the host's scene → stage.
            onPressed: () => setState(() {
              _layout = switch (_layout) {
                'stage' => 'grid',
                'grid' => 'scene',
                _ => 'stage',
              };
              debugPrint('ALLEZ_LAYOUT $_layout');
            }),
          ),
        ],
        bottom: PreferredSize(
          preferredSize: const Size.fromHeight(24),
          child: Text(_status, key: const Key('status')),
        ),
      ),
      body: room == null
          ? const Center(child: CircularProgressIndicator())
          : Stack(
              children: [
                Positioned.fill(child: _video(room)),
                Positioned(top: 0, right: 0, child: QualityBar(room)),
                if (ExampleConfig.data.isNotEmpty)
                  Positioned(
                    top: 60,
                    left: 0,
                    child: DataPanel(room, ExampleConfig.data),
                  ),
                Positioned(
                  left: 0,
                  right: 0,
                  bottom: 0,
                  child: ChatPanel(room),
                ),
              ],
            ),
    );
  }
}

class _LocalPreview extends StatelessWidget {
  const _LocalPreview(this.local);

  final LocalParticipant local;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: local.camera,
    builder: (context, stream, _) => stream == null
        ? const Center(child: Text('opening camera…'))
        : LiveVideoView(stream, mirror: ExampleConfig.camera == 'front'),
  );
}

class _RemoteGrid extends StatelessWidget {
  const _RemoteGrid(this.room, this.frames);

  final LiveRoom room;
  final Map<String, int> frames;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: room.subscriptions,
    builder: (context, all, _) {
      final subs = {
        for (final e in all.entries)
          if (e.value.track.kind == 'video') e.key: e.value,
      };
      return subs.isEmpty
          ? const Center(child: Text('waiting for a host…'))
          : ValueListenableBuilder(
              valueListenable: tileMode,
              builder: (context, mode, _) => ListView(
                children: [
                  for (final id in subs.keys)
                    // Visibility (not a bare Offstage) also switches tickers
                    // off, which is how RemoteVideoView sees "hidden".
                    Visibility(
                      visible: mode != TileMode.hidden,
                      maintainState: true,
                      child: _tile(
                        mode,
                        Stack(
                          children: [
                            RemoteVideoView(room: room, trackId: id),
                            FramesBadge(frames[id] ?? 0),
                          ],
                        ),
                      ),
                    ),
                ],
              ),
            );
    },
  );
}

/// A remote tile at the current [TileMode]'s size.
Widget _tile(TileMode mode, Widget child) => mode == TileMode.small
    ? Align(
        alignment: Alignment.topLeft,
        // About 160×90 physical pixels on a 2.6× screen.
        child: SizedBox(width: 61, height: 34, child: child),
      )
    : AspectRatio(aspectRatio: 9 / 16, child: child);
