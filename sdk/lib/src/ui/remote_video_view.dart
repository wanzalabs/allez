import 'package:allez/src/api/live_room.dart';
import 'package:allez/src/api/room_layers.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/ui/live_video_view.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

/// Renders a subscribed remote track and tells the server how it is shown:
/// hidden views get no video, and the view's size picks the quality, so small
/// tiles cost little and publishers stop sending what nobody watches.
///
/// "Visible" means mounted, with tickers on, and the app in the
/// foreground. Tickers are off under another route, in a hidden
/// `IndexedStack` child, and in `Visibility(visible: false, maintainState:
/// true)`. A bare `Offstage` keeps tickers on, so it is NOT seen as hidden:
/// use `Visibility` instead. A view partly scrolled off screen counts as
/// visible; lazy lists dispose views that scroll away.
class RemoteVideoView extends StatefulWidget {
  /// Creates the view.
  const RemoteVideoView({
    required this.room,
    required this.trackId,
    this.cover = false,
    this.placeholder = const SizedBox.expand(),
    super.key,
  });

  /// The room the track belongs to.
  final LiveRoom room;

  /// The remote track to show.
  final String trackId;

  /// Fill the box (crop) instead of fitting inside it.
  final bool cover;

  /// Shown until the track is subscribed.
  final Widget placeholder;

  /// Whether a widget at [context] is on screen as far as Flutter says:
  /// tickers on (off under a covered route) and no hidden ancestor
  /// `Visibility` (which also covers hidden `IndexedStack` children).
  @visibleForTesting
  static bool isShown(BuildContext context) =>
      TickerMode.valuesOf(context).enabled && Visibility.of(context);

  @override
  State<RemoteVideoView> createState() => _RemoteVideoViewState();
}

class _RemoteVideoViewState extends State<RemoteVideoView> {
  LayerView? _view;
  Size _size = Size.zero;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _report(); // TickerMode or the pixel ratio may have changed
  }

  @override
  void didUpdateWidget(RemoteVideoView old) {
    super.didUpdateWidget(old);
    if (old.trackId != widget.trackId || old.room != widget.room) {
      _view?.dispose();
      _view = null;
      _report();
    }
  }

  @override
  void dispose() {
    _view?.dispose();
    super.dispose();
  }

  void _report() {
    if (!mounted || widget.room.state.value.tracks[widget.trackId] == null) {
      return;
    }
    final view = _view ??= widget.room.layers.attachView(widget.trackId);
    final ratio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1;
    view.update(
      visible: RemoteVideoView.isShown(context),
      width: (_size.width * ratio).round(),
      height: (_size.height * ratio).round(),
    );
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final size = constraints.biggest;
      if (size != _size && size.isFinite) {
        _size = size;
        // Report after this frame: layout is not the time to send.
        SchedulerBinding.instance.addPostFrameCallback((_) => _report());
      }
      return ValueListenableBuilder<Map<String, RemoteMedia>>(
        valueListenable: widget.room.subscriptions,
        builder: (context, subs, _) {
          final media = subs[widget.trackId];
          return media == null
              ? widget.placeholder
              : LiveVideoView(
                  media.stream,
                  track: media.track,
                  cover: widget.cover,
                );
        },
      );
    },
  );
}
