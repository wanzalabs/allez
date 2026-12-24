import 'package:allez/src/api/live_room.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/ui/on_camera.dart';
import 'package:allez/src/ui/participant_tile.dart';
import 'package:flutter/material.dart';

/// Builds one tile of a layout.
typedef TileBuilder =
    Widget Function(BuildContext context, LiveParticipant participant);

/// Everyone on camera in a grid that re-flows as people join and leave. Up to
/// [maxVisible] tiles share the area; beyond that the grid scrolls, and tiles
/// scrolled away are disposed (so they stop receiving video).
class LiveGrid extends StatelessWidget {
  /// Creates the grid.
  const LiveGrid({
    required this.room,
    this.includeSelf = true,
    this.spacing = 4,
    this.maxVisible = 9,
    this.filter,
    this.tileBuilder,
    super.key,
  });

  /// The room.
  final LiveRoom room;

  /// Show your own tile.
  final bool includeSelf;

  /// Space between tiles.
  final double spacing;

  /// Most tiles before the grid scrolls.
  final int maxVisible;

  /// Keep only some of the people on camera.
  final bool Function(LiveParticipant participant)? filter;

  /// Your own tile; [LiveParticipantTile] by default.
  final TileBuilder? tileBuilder;

  Widget _tile(BuildContext context, LiveParticipant p) =>
      tileBuilder?.call(context, p) ??
      LiveParticipantTile(room: room, participantId: p.id);

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: room.state,
    builder: (context, s, _) {
      final people = onCamera(
        s,
        includeSelf: includeSelf,
      ).where((p) => filter?.call(p) ?? true).toList();
      if (people.isEmpty) return const SizedBox.shrink();
      return LayoutBuilder(
        builder: (context, box) {
          final aspect = box.maxHeight > 0 && box.maxHeight.isFinite
              ? box.maxWidth / box.maxHeight
              : 9 / 16;
          final fits = people.length <= maxVisible;
          final cols = fits ? columnsFor(people.length, aspect) : 3;
          final rows = (people.length / cols).ceil();
          final tileW = (box.maxWidth - spacing * (cols - 1)) / cols;
          final tileH = fits && box.maxHeight.isFinite
              ? (box.maxHeight - spacing * (rows - 1)) / rows
              : tileW;
          return GridView.builder(
            padding: EdgeInsets.zero,
            physics: fits ? const NeverScrollableScrollPhysics() : null,
            itemCount: people.length,
            gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
              crossAxisCount: cols,
              mainAxisSpacing: spacing,
              crossAxisSpacing: spacing,
              childAspectRatio: tileW / tileH,
            ),
            itemBuilder: (context, i) => KeyedSubtree(
              key: ValueKey(people[i].id),
              child: _tile(context, people[i]),
            ),
          );
        },
      );
    },
  );
}
