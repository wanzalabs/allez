import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Full screen when the phone is turned sideways: the
/// system bars and the app bar go away and the video fills the screen. A
/// tap shows [controls] (chat, quality) over it; they fade out after
/// [hideAfter]. Turning back upright restores the normal screen.
class LandscapeViewer extends StatefulWidget {
  /// Creates the viewer.
  const LandscapeViewer({
    required this.video,
    required this.controls,
    this.hideAfter = const Duration(seconds: 4),
    super.key,
  });

  /// The video (stage or grid), filling the screen.
  final Widget video;

  /// What a tap shows over the video.
  final Widget controls;

  /// How long the controls stay after a tap.
  final Duration hideAfter;

  @override
  State<LandscapeViewer> createState() => _LandscapeViewerState();
}

class _LandscapeViewerState extends State<LandscapeViewer> {
  var _controls = false;
  Timer? _hide;

  @override
  void initState() {
    super.initState();
    unawaited(
      SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky),
    );
  }

  @override
  void dispose() {
    _hide?.cancel();
    unawaited(SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge));
    super.dispose();
  }

  void _toggle() {
    _hide?.cancel();
    setState(() => _controls = !_controls);
    if (_controls) _hide = Timer(widget.hideAfter, _fade);
  }

  void _fade() {
    if (mounted) setState(() => _controls = false);
  }

  /// Using the controls (typing a comment) keeps them up.
  void _keep() {
    _hide?.cancel();
    _hide = Timer(widget.hideAfter, _fade);
  }

  @override
  // Material: text and inputs need it (outside a Scaffold they'd be
  // drawn with the debug underline).
  Widget build(BuildContext context) => Material(
    color: Colors.black,
    child: Stack(
      fit: StackFit.expand,
      children: [
        GestureDetector(
          key: const Key('landscape-video'),
          behavior: HitTestBehavior.opaque,
          onTap: _toggle,
          child: widget.video,
        ),
        IgnorePointer(
          ignoring: !_controls,
          child: AnimatedOpacity(
            key: const Key('landscape-controls'),
            opacity: _controls ? 1 : 0,
            duration: const Duration(milliseconds: 200),
            child: Listener(
              onPointerDown: (_) => _keep(),
              child: widget.controls,
            ),
          ),
        ),
      ],
    ),
  );
}
