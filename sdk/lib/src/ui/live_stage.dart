import 'package:allez/src/api/live_room.dart';
import 'package:allez/src/api/room_layers.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/ui/live_grid.dart';
import 'package:allez/src/ui/on_camera.dart';
import 'package:allez/src/ui/participant_tile.dart';
import 'package:flutter/material.dart';

/// Where a stage's small squares go.
enum StripSide {
  /// A column on the right.
  right,

  /// A row along the bottom.
  bottom,
}

/// One main tile filling the area and a strip of small squares for
/// everyone else. The main person is [main] if given, else the
/// dominant speaker with [followSpeaker], else the first host. Their camera
/// asks for high priority, so under bandwidth pressure it keeps its quality
/// first; the small squares get the low layer by their size.
class LiveStage extends StatefulWidget {
  /// Creates the stage.
  const LiveStage({
    required this.room,
    this.main,
    this.side = StripSide.right,
    this.overlay = true,
    this.squareSize = 96,
    this.spacing = 6,
    this.includeSelf = true,
    this.followSpeaker = false,
    this.onTap,
    this.tileBuilder,
    super.key,
  });

  /// The room.
  final LiveRoom room;

  /// Who fills the stage (a user id); the first host if null or not on
  /// camera.
  final String? main;

  /// Where the squares go.
  final StripSide side;

  /// Squares over the main video (true) or beside it.
  final bool overlay;

  /// A square's side.
  final double squareSize;

  /// Space between squares and around the strip.
  final double spacing;

  /// Show your own tile.
  final bool includeSelf;

  /// The main tile follows whoever has the floor (the dominant speaker),
  /// unless [main] pins someone. Off by default: a stage that moves can
  /// distract.
  final bool followSpeaker;

  /// A square was tapped (e.g. pin that person to the main tile).
  final void Function(LiveParticipant participant)? onTap;

  /// Your own tile; [LiveParticipantTile] by default.
  final TileBuilder? tileBuilder;

  @override
  State<LiveStage> createState() => _LiveStageState();
}

class _LiveStageState extends State<LiveStage> {
  /// The camera track we asked high priority for.
  String? _prioritized;

  @override
  void initState() {
    super.initState();
    widget.room.state.addListener(_sync);
    widget.room.speakers.addListener(_sync);
    WidgetsBinding.instance.addPostFrameCallback((_) => _sync());
  }

  @override
  void didUpdateWidget(LiveStage old) {
    super.didUpdateWidget(old);
    if (old.room != widget.room) {
      old.room.state.removeListener(_sync);
      old.room.speakers.removeListener(_sync);
      widget.room.state.addListener(_sync);
      widget.room.speakers.addListener(_sync);
    }
    _sync();
  }

  @override
  void dispose() {
    widget.room.state.removeListener(_sync);
    widget.room.speakers.removeListener(_sync);
    _setPriority(_prioritized, LivePriority.normal);
    super.dispose();
  }

  LiveParticipant? _main(RoomState s, List<LiveParticipant> people) =>
      people.where((p) => p.id == widget.main).firstOrNull ??
      (widget.followSpeaker
          ? people
                .where((p) => p.id == widget.room.speakers.value.dominant)
                .firstOrNull
          : null) ??
      people.where((p) => p.role == LiveRole.host).firstOrNull ??
      people.firstOrNull;

  /// The main person's camera gets high priority; the previous one back
  /// to normal.
  void _sync() {
    final s = widget.room.state.value;
    final main = _main(s, onCamera(s, includeSelf: widget.includeSelf));
    final camera = main == null || main.id == s.selfId
        ? null
        : cameraOf(s, main.id)?.id;
    if (camera == _prioritized) return;
    _setPriority(_prioritized, LivePriority.normal);
    _setPriority(camera, LivePriority.high);
    _prioritized = camera;
  }

  void _setPriority(String? trackId, LivePriority priority) {
    if (trackId == null) return;
    widget.room.layers.setPriority(trackId, priority).ignore();
  }

  Widget _tile(BuildContext context, LiveParticipant p) =>
      widget.tileBuilder?.call(context, p) ??
      LiveParticipantTile(room: widget.room, participantId: p.id);

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([widget.room.state, widget.room.speakers]),
    builder: (context, _) {
      final s = widget.room.state.value;
      final people = onCamera(s, includeSelf: widget.includeSelf);
      final main = _main(s, people);
      if (main == null) return const SizedBox.shrink();
      final others = people.where((p) => p.id != main.id).toList();
      final right = widget.side == StripSide.right;
      final strip = SingleChildScrollView(
        scrollDirection: right ? Axis.vertical : Axis.horizontal,
        padding: EdgeInsets.all(widget.spacing),
        child: Flex(
          direction: right ? Axis.vertical : Axis.horizontal,
          children: [
            for (final p in others)
              Padding(
                key: ValueKey(p.id),
                padding: right
                    ? EdgeInsets.only(bottom: widget.spacing)
                    : EdgeInsets.only(right: widget.spacing),
                child: GestureDetector(
                  onTap: widget.onTap == null ? null : () => widget.onTap!(p),
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(8),
                    child: SizedBox.square(
                      dimension: widget.squareSize,
                      child: _tile(context, p),
                    ),
                  ),
                ),
              ),
          ],
        ),
      );
      final mainTile = KeyedSubtree(
        key: ValueKey('main-${main.id}'),
        child: _tile(context, main),
      );
      if (others.isEmpty) return mainTile;
      if (widget.overlay) {
        return Stack(
          fit: StackFit.expand,
          children: [
            mainTile,
            if (right)
              Positioned(top: 0, right: 0, bottom: 0, child: strip)
            else
              Positioned(left: 0, right: 0, bottom: 0, child: strip),
          ],
        );
      }
      return Flex(
        direction: right ? Axis.horizontal : Axis.vertical,
        children: [
          Expanded(child: mainTile),
          strip,
        ],
      );
    },
  );
}
