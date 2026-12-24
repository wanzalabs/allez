import 'dart:math' as math;
import 'dart:ui' show Rect;

import 'package:meta/meta.dart';

/// The room state key a host sets to switch the scene.
const String sceneKey = 'scene';

/// How the stage is arranged.
enum SceneLayout {
  /// Everyone the same size.
  grid,

  /// One person large, the other cameras in a strip beside them (below,
  /// on portrait).
  spotlight,

  /// "Presentation": the shared screen large, the cameras in the strip,
  /// the presenter's first. The wire value is `screen`.
  screen,
}

/// The layout a host picked, which recordings, restreams and every
/// `LiveSceneStage` follow.
@immutable
final class Scene {
  /// Creates a scene.
  const Scene(this.layout, {this.focus});

  /// Reads a `scene` state value. Anything invalid is the grid, as the
  /// server reads it.
  factory Scene.parse(Object? value) {
    if (value is! Map) return const Scene(SceneLayout.grid);
    final layout = SceneLayout.values
        .where((l) => l.name == value['layout'])
        .firstOrNull;
    if (layout == null) return const Scene(SceneLayout.grid);
    final focus = value['focus'];
    return Scene(layout, focus: focus is String ? focus : null);
  }

  /// The arrangement.
  final SceneLayout layout;

  /// Spotlight: the user id in the main tile (none: the first host).
  final String? focus;

  /// The state value, for `room.shared.set(sceneKey, scene.toJson())`.
  Map<String, Object> toJson() => {
    'layout': layout.name,
    if (focus != null) 'focus': focus!,
  };

  @override
  bool operator ==(Object other) =>
      other is Scene && other.layout == layout && other.focus == focus;

  @override
  int get hashCode => Object.hash(layout, focus);
}

/// A video that may be on the stage, in draw order: join order, a
/// person's camera before their screen share.
final class StageVideo {
  /// Creates a video.
  const StageVideo({
    required this.id,
    required this.owner,
    required this.screen,
    required this.host,
  });

  /// The track id.
  final String id;

  /// Its owner's user id.
  final String owner;

  /// A screen share (else a camera).
  final bool screen;

  /// Its owner is a host.
  final bool host;
}

const _maxTiles = 9;
const _maxThumbs = 4;

int _even(int v) => v & ~1;

/// Where each video goes, as fractions of the stage, by the server
/// compositor's arithmetic (`layout.rs`) on its 720p canvas, so a viewer
/// sees what recordings and restreams get. Later tiles draw on top.
List<(String, Rect)> arrangeScene(
  Scene scene,
  List<StageVideo> videos, {
  required bool landscape,
}) {
  final (w, h) = landscape ? (1280, 720) : (720, 1280);
  Rect frac((int, int, int, int) t) =>
      Rect.fromLTWH(t.$1 / w, t.$2 / h, t.$3 / w, t.$4 / h);
  return [
    for (final (id, tile) in _arrange(scene, videos, w, h)) (id, frac(tile)),
  ];
}

typedef _Tile = (int, int, int, int);

List<(String, _Tile)> _arrange(
  Scene scene,
  List<StageVideo> videos,
  int w,
  int h,
) {
  switch (scene.layout) {
    case SceneLayout.grid:
      final shown = videos.take(_maxTiles).toList();
      final tiles = _grid(shown.length, w, h);
      return [for (var i = 0; i < shown.length; i++) (shown[i].id, tiles[i])];
    case SceneLayout.spotlight:
      final cameras = videos.where((v) => !v.screen).toList();
      final pool = cameras.isEmpty ? videos : cameras;
      final main =
          pool.where((v) => v.owner == scene.focus).firstOrNull ??
          pool.where((v) => v.host).firstOrNull ??
          pool.firstOrNull;
      if (main == null) return const [];
      final others = pool.where((v) => v != main).take(_maxThumbs).toList();
      return _staged(main, others, w, h);
    case SceneLayout.screen:
      final screen = videos.where((v) => v.screen).firstOrNull;
      if (screen == null) {
        return _arrange(const Scene(SceneLayout.spotlight), videos, w, h);
      }
      // The cameras, the presenter's first (a stable sort).
      final cameras = videos.where((v) => !v.screen).toList();
      final ordered = [
        ...cameras.where((v) => v.owner == screen.owner),
        ...cameras.where((v) => v.owner != screen.owner),
      ].take(_maxThumbs).toList();
      return _staged(screen, ordered, w, h);
  }
}

List<(String, _Tile)> _staged(
  StageVideo main,
  List<StageVideo> others,
  int w,
  int h,
) {
  final (big, strip) = _stage(others.length, w, h);
  return [
    (main.id, big),
    for (var i = 0; i < others.length; i++) (others[i].id, strip[i]),
  ];
}

/// The grid: the smallest square of columns that fits, a 1/64 gutter, the
/// last row centred; one video fills the canvas.
List<_Tile> _grid(int n, int w, int h) {
  if (n == 0) return const [];
  if (n == 1) return [(0, 0, w, h)];
  var cols = 1;
  while (cols * cols < n) {
    cols++;
  }
  final rows = (n + cols - 1) ~/ cols;
  final gap = _even(math.max(w, h) ~/ 64);
  final tw0 = _even(math.max(0, w - gap * (cols + 1)) ~/ cols);
  final th0 = _even(math.max(0, h - gap * (rows + 1)) ~/ rows);
  final (tw, th) = w >= h
      ? (
          math.min(tw0, _even(th0 * 16 ~/ 9)),
          math.min(th0, _even(tw0 * 9 ~/ 16)),
        )
      : (
          math.min(tw0, _even(th0 * 9 ~/ 16)),
          math.min(th0, _even(tw0 * 16 ~/ 9)),
        );
  final sw = tw + gap;
  final sh = th + gap;
  final x0 = math.max(0, w - (sw * cols - gap)) ~/ 2;
  final y0 = math.max(0, h - (sh * rows - gap)) ~/ 2;
  return [
    for (var i = 0; i < n; i++)
      (
        _even(
          x0 +
              (i ~/ cols + 1 == rows ? (cols * rows - n) * sw ~/ 2 : 0) +
              (i % cols) * sw,
        ),
        _even(y0 + (i ~/ cols) * sh),
        tw,
        th,
      ),
  ];
}

/// Spotlight and Presentation: a main tile and a strip sized for four
/// beside it (below, on portrait), with the gutter. Nobody else: the main
/// video fills the canvas.
(_Tile, List<_Tile>) _stage(int others, int w, int h) {
  if (others == 0) return ((0, 0, w, h), const []);
  final portrait = h > w;
  final long = math.max(w, h);
  final short = math.min(w, h);
  final gap = _even(long ~/ 64);
  final sh0 = _even(math.max(0, short - gap * (_maxThumbs + 1)) ~/ _maxThumbs);
  final sw = _even(sh0 * 16 ~/ 9);
  final sh = _even(sw * 9 ~/ 16);
  final aw = math.max(0, long - (gap * 3 + sw));
  final ah = math.max(0, short - gap * 2);
  final mw = _even(math.min(aw, ah * 16 ~/ 9));
  final mh = _even(mw * 9 ~/ 16);
  final count = math.min(others, _maxThumbs);
  final y0 = math.max(0, short - (count * sh + (count - 1) * gap)) ~/ 2;
  _Tile tile(int x, int y, int tw, int th) => portrait
      ? (_even(y), _even(x), _even(th), _even(tw))
      : (_even(x), _even(y), _even(tw), _even(th));
  return (
    tile(gap, (short - mh) ~/ 2, mw, mh),
    [
      for (var i = 0; i < count; i++)
        tile(long - gap - sw, y0 + i * (sh + gap), sw, sh),
    ],
  );
}
