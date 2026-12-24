import 'package:allez/src/core/models.dart';

/// Who gets a tile: participants who publish a track, plus hosts
/// and co-hosts even before they do; hosts first, then in join order (the
/// participant index grows with each join), so tiles don't jump around.
List<LiveParticipant> onCamera(RoomState s, {bool includeSelf = true}) {
  final publishing = {for (final t in s.tracks.values) t.ownerId};
  final people =
      [
        for (final p in s.participants.values)
          if ((includeSelf || p.id != s.selfId) &&
              (publishing.contains(p.id) ||
                  p.role == LiveRole.host ||
                  p.role == LiveRole.cohost))
            p,
      ]..sort((a, b) {
        final host =
            (b.role == LiveRole.host ? 1 : 0) -
            (a.role == LiveRole.host ? 1 : 0);
        return host != 0 ? host : a.index.compareTo(b.index);
      });
  return people;
}

/// [userId]'s camera track, if published.
LiveTrack? cameraOf(RoomState s, String userId) => s.tracks.values
    .where(
      (t) =>
          t.ownerId == userId &&
          t.kind == LiveTrackKind.video &&
          t.source == 'camera',
    )
    .firstOrNull;

/// Whether [userId]'s microphone is off: not published, or paused.
bool micOffOf(RoomState s, String userId) {
  final mic = s.tracks.values
      .where((t) => t.ownerId == userId && t.kind == LiveTrackKind.audio)
      .firstOrNull;
  return mic == null || mic.paused;
}

/// Tile columns for [count] people in a box of [aspect] (width / height):
/// the grid with the least empty space and tiles closest to a video shape
/// (3:4 in a portrait box, 4:3 in a landscape one: between square and the
/// cameras' 9:16 / 16:9).
int columnsFor(int count, double aspect) {
  if (count <= 1) return 1;
  final target = aspect < 1 ? 3 / 4 : 4 / 3;
  var best = 1;
  var bestScore = double.infinity;
  for (var cols = 1; cols <= count; cols++) {
    final rows = (count / cols).ceil();
    final empty = cols * rows - count;
    // A tile's shape against the target: 1 is a perfect match.
    final tileAspect = aspect * rows / cols;
    final shape = tileAspect > target
        ? tileAspect / target
        : target / tileAspect;
    final score = empty * 2 + shape;
    if (score < bestScore) {
      bestScore = score;
      best = cols;
    }
  }
  return best;
}
