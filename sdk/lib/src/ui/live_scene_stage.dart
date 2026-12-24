import 'package:allez/src/api/live_room.dart';
import 'package:allez/src/core/models.dart';
import 'package:allez/src/ui/live_grid.dart';
import 'package:allez/src/ui/participant_tile.dart';
import 'package:allez/src/ui/remote_video_view.dart';
import 'package:allez/src/ui/scene.dart';
import 'package:flutter/material.dart';

/// The stage as the host set it: Grid, Spotlight or
/// Presentation, with the same arrangement as the room's recordings and
/// restreams, in a box of the live's shape that fits the space given.
/// It follows the room's `scene` state key as the host changes it.
///
/// Cameras use [LiveParticipantTile] (or [tileBuilder]); screen shares are
/// fitted whole.
class LiveSceneStage extends StatelessWidget {
  /// Creates the stage.
  const LiveSceneStage({
    required this.room,
    this.landscape,
    this.tileBuilder,
    this.background = const Color(0xFF000000),
    this.onTap,
    super.key,
  });

  /// The room.
  final LiveRoom room;

  /// The live's shape; by default the first host's camera's, else portrait.
  final bool? landscape;

  /// A camera's tile; [LiveParticipantTile] by default.
  final TileBuilder? tileBuilder;

  /// Gutters and empty areas.
  final Color background;

  /// A camera's tile was tapped (e.g. a host spotlighting that person).
  final void Function(LiveParticipant participant)? onTap;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: room.state,
    builder: (context, s, _) {
      final scene = Scene.parse(s.shared[sceneKey]?.value);
      final people = s.participants;
      final tracks =
          s.tracks.values
              .where(
                (t) =>
                    t.kind == LiveTrackKind.video &&
                    people.containsKey(t.ownerId),
              )
              .toList()
            // Join order, a person's camera before their screen share, as
            // the server orders them.
            ..sort((a, b) {
              final byJoin = people[a.ownerId]!.index.compareTo(
                people[b.ownerId]!.index,
              );
              if (byJoin != 0) return byJoin;
              final byScreen = (a.source == 'camera' ? 0 : 1).compareTo(
                b.source == 'camera' ? 0 : 1,
              );
              return byScreen != 0 ? byScreen : a.id.compareTo(b.id);
            });
      bool host(String id) => people[id]?.role == LiveRole.host;
      final wide =
          landscape ??
          tracks
              .where((t) => t.source == 'camera' && host(t.ownerId))
              .firstOrNull
              ?.landscape ??
          false;
      final byId = {for (final t in tracks) t.id: t};
      final placed = arrangeScene(scene, [
        for (final t in tracks)
          StageVideo(
            id: t.id,
            owner: t.ownerId,
            screen: t.source == 'screen',
            host: host(t.ownerId),
          ),
      ], landscape: wide);
      final multi = placed.length > 1;
      return Center(
        child: AspectRatio(
          aspectRatio: wide ? 16 / 9 : 9 / 16,
          child: ColoredBox(
            color: background,
            child: LayoutBuilder(
              builder: (context, box) => Stack(
                children: [
                  for (final (id, r) in placed)
                    Positioned(
                      key: ValueKey(id),
                      left: r.left * box.maxWidth,
                      top: r.top * box.maxHeight,
                      width: r.width * box.maxWidth,
                      height: r.height * box.maxHeight,
                      child: ClipRRect(
                        borderRadius: BorderRadius.circular(multi ? 6 : 0),
                        child: ColoredBox(
                          color: multi ? const Color(0xFF111111) : background,
                          child: _tile(
                            context,
                            byId[id]!,
                            people[byId[id]!.ownerId]!,
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ),
        ),
      );
    },
  );

  Widget _tile(BuildContext context, LiveTrack t, LiveParticipant p) {
    if (t.source == 'screen') {
      return RemoteVideoView(room: room, trackId: t.id);
    }
    final tile =
        tileBuilder?.call(context, p) ??
        LiveParticipantTile(room: room, participantId: p.id);
    return onTap == null
        ? tile
        : GestureDetector(onTap: () => onTap!(p), child: tile);
  }
}
