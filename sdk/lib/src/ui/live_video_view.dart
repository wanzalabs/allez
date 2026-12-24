import 'package:flutter/widgets.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';

/// Renders a local or remote video stream.
class LiveVideoView extends StatefulWidget {
  /// Creates the view.
  const LiveVideoView(
    this.stream, {
    this.track,
    this.mirror = false,
    this.cover = false,
    super.key,
  });

  /// The stream to render.
  final MediaStream stream;

  /// The video track of [stream] to draw; the first one if null. Everything
  /// a person sends arrives in one stream, a camera they stopped included,
  /// so a received video needs its track.
  final MediaStreamTrack? track;

  /// Mirror horizontally (use for the local front camera).
  final bool mirror;

  /// Fill the box (crop) instead of fitting inside it.
  final bool cover;

  @override
  State<LiveVideoView> createState() => _LiveVideoViewState();
}

class _LiveVideoViewState extends State<LiveVideoView> {
  final _renderer = RTCVideoRenderer();
  var _ready = false;

  @override
  void initState() {
    super.initState();
    _attach();
  }

  Future<void> _attach() async {
    await _renderer.initialize();
    if (!mounted) return;
    _draw();
    setState(() => _ready = true);
  }

  void _draw() => _renderer
      .setSrcObject(stream: widget.stream, trackId: widget.track?.id)
      .ignore();

  @override
  void didUpdateWidget(LiveVideoView old) {
    super.didUpdateWidget(old);
    if (_ready &&
        (old.stream != widget.stream || old.track?.id != widget.track?.id)) {
      _draw();
    }
  }

  @override
  void dispose() {
    _renderer.srcObject = null;
    _renderer.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) return const SizedBox.expand();
    return RTCVideoView(
      _renderer,
      mirror: widget.mirror,
      objectFit: widget.cover
          ? RTCVideoViewObjectFit.RTCVideoViewObjectFitCover
          : RTCVideoViewObjectFit.RTCVideoViewObjectFitContain,
    );
  }
}
