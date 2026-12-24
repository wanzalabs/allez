import 'dart:async';

import 'package:allez/allez.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/fake_server.dart';

/// Records what `RemoteVideoView.isShown` says where it is placed.
class _Probe extends StatefulWidget {
  const _Probe(this.results, this.name);

  final Map<String, bool> results;
  final String name;

  @override
  State<_Probe> createState() => _ProbeState();
}

class _ProbeState extends State<_Probe> {
  @override
  Widget build(BuildContext context) {
    widget.results[widget.name] = RemoteVideoView.isShown(context);
    return const SizedBox(width: 10, height: 10);
  }
}

void main() {
  testWidgets('what counts as shown', (tester) async {
    final r = <String, bool>{};
    await tester.pumpWidget(
      MaterialApp(
        home: Column(
          children: [
            _Probe(r, 'plain'),
            IndexedStack(
              children: [_Probe(r, 'tab shown'), _Probe(r, 'tab hidden')],
            ),
            Visibility(
              visible: false,
              maintainState: true,
              child: _Probe(r, 'visibility'),
            ),
            TickerMode(enabled: false, child: _Probe(r, 'tickers off')),
            Offstage(child: _Probe(r, 'offstage')),
          ],
        ),
      ),
    );
    expect(r, {
      'plain': true,
      'tab shown': true,
      'tab hidden': false,
      'visibility': false,
      'tickers off': false,
      'offstage': true, // documented: a bare Offstage is not detected
    });
  });

  testWidgets('a route covered by another is not shown', (tester) async {
    final r = <String, bool>{};
    final nav = GlobalKey<NavigatorState>();
    await tester.pumpWidget(
      MaterialApp(navigatorKey: nav, home: _Probe(r, 'first')),
    );
    expect(r['first'], true);
    unawaited(
      nav.currentState!.push(
        MaterialPageRoute<void>(builder: (_) => const SizedBox()),
      ),
    );
    await tester.pumpAndSettle();
    expect(r['first'], false);
  });

  testWidgets('RemoteVideoView reports size, hiding and track changes', (
    tester,
  ) async {
    // flutter_webrtc's renderer talks to the platform; answer it.
    final drawn = <Object?>[];
    final messenger = tester.binding.defaultBinaryMessenger
      ..setMockMethodCallHandler(
        const MethodChannel('FlutterWebRTC.Method'),
        (call) async {
          if (call.method == 'videoRendererSetSrcObject') {
            drawn.add((call.arguments as Map)['trackId']);
          }
          return {'textureId': 1};
        },
      );
    for (final name in ['FlutterWebRTC/Texture1', 'FlutterWebRTC.Event']) {
      messenger.setMockStreamHandler(
        EventChannel(name),
        MockStreamHandler.inline(onListen: (_, _) {}),
      );
    }
    final server = FakeServer();
    final room = await tester.runAsync(() async {
      final room = await connectTo(server);
      server.handler = (env) => switch (env['t']) {
        'test.push' => [
          for (final id in ['t1', 't2'])
            Push('track.published', {
              'track': {
                'track_id': id,
                'owner': id == 't1' ? 'a' : 'b',
                'kind': 'video',
                'source': 'camera',
                'paused': false,
              },
              'rev': 5,
            }),
        ],
        'media.set_visibility' => [Reply('ok', {})],
        _ => null,
      };
      server.conns.last.send('{"v":0,"t":"test.push","ts":1,"d":{}}');
      await until(() => room.subscriptions.value.length == 2);
      return room;
    });
    List<Map<String, dynamic>> sent() =>
        server.of('media.set_visibility').map(FakeServer.payload).toList();

    Future<void> show({
      String track = 't1',
      double w = 100,
      bool tickers = true,
    }) async {
      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(devicePixelRatio: 2),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: TickerMode(
              enabled: tickers,
              child: Center(
                child: SizedBox(
                  width: w,
                  height: w / 2,
                  child: RemoteVideoView(room: room!, trackId: track),
                ),
              ),
            ),
          ),
        ),
      );
      // The post-frame report, then the debounce (on the test's clock),
      // then the request's round trip (real async).
      await tester.pump();
      await tester.pump(RoomLayers.viewDebounce * 2);
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      await tester.pump();
    }

    await show();
    expect(sent().last, {
      'consumer_id': 'cons-t1',
      'visible': true,
      'size': {'w': 200, 'h': 100},
    });
    await show(w: 50);
    expect(sent().last['size'], {'w': 100, 'h': 50}, reason: 'resized');
    await show(w: 50, tickers: false);
    expect(sent().last['visible'], false, reason: 'tickers off');
    // One stream may hold several videos of a person (a camera they stopped,
    // their screen): the track itself has to be named.
    expect(drawn, ['media-t1']);
    await show(track: 't2', w: 50);
    expect(drawn.last, 'media-t2');
    expect(
      sent().where((s) => s['consumer_id'] == 'cons-t1').last['visible'],
      false,
      reason: 'the old view of t1 is gone',
    );
    expect(sent().last, {
      'consumer_id': 'cons-t2',
      'visible': true,
      'size': {'w': 100, 'h': 50},
    });
    await tester.pumpWidget(const SizedBox());
    await tester.runAsync(() => room!.disconnect());
  });
}
