import 'dart:convert';
import 'dart:io';

import 'package:allez/allez.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('scenes read like the server reads them', () {
    expect(
      Scene.parse(const {'layout': 'spotlight', 'focus': 'ann'}),
      const Scene(SceneLayout.spotlight, focus: 'ann'),
    );
    for (final bad in [
      null,
      'grid',
      {'layout': 'solo'},
      {'layout': 'scene'},
    ]) {
      expect(Scene.parse(bad), const Scene(SceneLayout.grid));
    }
    expect(const Scene(SceneLayout.screen).toJson(), {'layout': 'screen'});
  });

  // The fixture the server's compositor (layout.rs) and the TS client also
  // test against.
  test('every tile goes where the compositor draws it', () {
    final fixture =
        jsonDecode(
              File(
                '../protocol/fixtures/scene-layouts.json',
              ).readAsStringSync(),
            )
            as Map<String, dynamic>;
    final cases = (fixture['cases'] as List).cast<Map<String, dynamic>>();
    expect(cases.length, greaterThanOrEqualTo(40));
    for (final c in cases) {
      final canvas = (c['canvas'] as List).cast<int>();
      final videos = [
        for (final v in (c['videos'] as List).cast<Map<String, dynamic>>())
          StageVideo(
            id: v['id'] as String,
            owner: v['owner'] as String,
            screen: v['screen'] as bool,
            host: v['host'] as bool,
          ),
      ];
      final got = [
        for (final (id, r) in arrangeScene(
          Scene.parse(c['scene']),
          videos,
          landscape: canvas[0] > canvas[1],
        ))
          [
            id,
            (r.left * canvas[0]).round(),
            (r.top * canvas[1]).round(),
            (r.width * canvas[0]).round(),
            (r.height * canvas[1]).round(),
          ],
      ];
      expect(got, c['tiles'], reason: '${c['name']} on $canvas');
    }
  });
}
