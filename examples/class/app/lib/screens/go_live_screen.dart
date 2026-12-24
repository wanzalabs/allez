import 'dart:async';

import 'package:flutter/material.dart';
import 'package:live_class/screens/coach_screen.dart';
import 'package:live_class/screens/go_live_parts.dart';
import 'package:live_class/screens/member_parts.dart';
import 'package:live_class/session/backend.dart';
import 'package:live_class/session/devices.dart';
import 'package:live_class/session/preview.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/pills.dart';
import 'package:live_class/ui/sheets.dart';
import 'package:live_class/ui/switch_row.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// Before the coach goes live: their camera, and the choices for it.
class GoLiveScreen extends StatefulWidget {
  const GoLiveScreen({
    required this.info,
    required this.devices,
    required this.onGoLive,
    required this.onClose,
    super.key,
  });

  final ClassInfo info;
  final Devices devices;

  /// Goes live with the preview; false if that didn't work.
  final Future<bool> Function(LivePreview preview, {required bool landscape})
  onGoLive;
  final VoidCallback onClose;

  @override
  State<GoLiveScreen> createState() => _GoLiveScreenState();
}

class _GoLiveScreenState extends State<GoLiveScreen> {
  late final _preview = Preview(widget.devices);
  var _landscape = false;
  var _starting = false;

  @override
  void dispose() {
    _preview.dispose();
    super.dispose();
  }

  /// The screen turns at once, so the preview is what people will see.
  void _turn(bool landscape) {
    setState(() => _landscape = landscape);
    unawaited(turnScreen(landscape: landscape));
  }

  Future<void> _goLive() async {
    final live = _preview.live;
    if (live == null) return;
    setState(() => _starting = true);
    final started = await widget.onGoLive(live, landscape: _landscape);
    if (mounted && !started) setState(() => _starting = false);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([_preview, widget.devices]),
    builder: (context, _) {
      if (MediaQuery.orientationOf(context) == Orientation.landscape) {
        return Row(
          children: [
            Expanded(child: _picture(context)),
            _side(context),
          ],
        );
      }
      return Column(
        children: [
          // The picture runs on under the round corners of the sheet.
          Expanded(child: _picture(context, under: 24)),
          SheetFrame(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(20, 12, 20, 12),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                spacing: 12,
                children: [_choices(context), _button()],
              ),
            ),
          ),
        ],
      );
    },
  );

  /// The settings beside the picture, when the phone lies.
  Widget _side(BuildContext context) {
    final edges = MediaQuery.paddingOf(context);
    return Container(
      width: 340 + edges.right,
      color: Palette.sheet,
      padding: EdgeInsets.fromLTRB(16, 14, 16 + edges.right, 12 + edges.bottom),
      child: Column(
        spacing: 12,
        children: [
          Expanded(child: SingleChildScrollView(child: _choices(context))),
          _button(),
        ],
      ),
    );
  }

  Widget _picture(BuildContext context, {double under = 0}) {
    final live = _preview.live;
    final stream = live?.camera.value;
    return Stack(
      fit: StackFit.expand,
      clipBehavior: Clip.none,
      children: [
        Positioned(
          left: 0,
          right: 0,
          top: 0,
          bottom: -under,
          child: stream == null
              ? NoCamera(denied: _preview.denied)
              : LiveVideoView(
                  stream,
                  mirror: live!.cameraFacesFront,
                  cover: true,
                ),
        ),
        const Shade(top: 140, bottom: 0),
        _header(context),
        Align(
          alignment: Alignment.bottomCenter,
          child: Padding(
            padding: const EdgeInsets.only(bottom: 12),
            child: Glass(
              radius: 8,
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
              child: Text(
                'Your preview',
                style: font(
                  11,
                  weight: FontWeight.w600,
                  color: const Color(0xFFD4D4D8),
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }

  Widget _header(BuildContext context) => Positioned(
    left: 12 + MediaQuery.paddingOf(context).left,
    right: 12,
    top: MediaQuery.paddingOf(context).top + 14,
    child: Row(
      children: [
        Glass(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
          child: Row(
            spacing: 6,
            children: [
              Dot(
                color: widget.info.live ? Palette.red : Palette.muted,
                size: 7,
              ),
              Text(
                widget.info.live ? 'Live now' : 'Not live yet',
                style: font(12, weight: FontWeight.w700),
              ),
            ],
          ),
        ),
        const Spacer(),
        Tap(
          label: 'Close',
          onTap: widget.onClose,
          child: const Glass(
            width: 36,
            height: 36,
            child: Center(child: AppIcon(AppIcons.close)),
          ),
        ),
      ],
    ),
  );

  Widget _choices(BuildContext context) {
    final info = widget.info;
    final devices = widget.devices;
    final camera = devices.camera;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: [
        ClassTitle('STARTS ${info.time} · ${info.minutes} MIN', info.title),
        Row(
          spacing: 8,
          children: [
            Expanded(
              child: SwitchRow(
                icon: _preview.cameraOn ? AppIcons.camera : AppIcons.cameraOff,
                iconColor: _preview.cameraOn ? Palette.green : Palette.muted,
                label: 'Camera',
                height: 40,
                on: _preview.cameraOn,
                onTap: () => _preview.setCamera(on: !_preview.cameraOn),
              ),
            ),
            Expanded(
              child: SwitchRow(
                icon: _preview.microphoneOn ? AppIcons.mic : AppIcons.micOff,
                iconColor: _preview.microphoneOn
                    ? Palette.green
                    : Palette.muted,
                label: 'Mic',
                height: 40,
                on: _preview.microphoneOn,
                onTap: () => _preview.setMicrophone(on: !_preview.microphoneOn),
              ),
            ),
          ],
        ),
        Column(
          spacing: 8,
          children: [
            InputRow(
              icon: AppIcons.camera,
              title: 'Camera input',
              name: camera == null ? 'None' : devices.nameOf(camera),
              onTap: () async {
                final picked = await pickCamera(context, devices);
                if (picked != null) unawaited(_preview.useCamera(picked));
              },
            ),
            InputRow(
              icon: AppIcons.mic,
              title: 'Audio input',
              name: devices.microphone?.label ?? 'None',
              level: _preview.live?.microphoneLevel,
              onTap: () async {
                final picked = await pickMicrophone(context, devices);
                if (picked != null) unawaited(_preview.useMicrophone(picked));
              },
            ),
          ],
        ),
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 6,
          children: [
            Text(
              'Stream orientation',
              style: font(12, weight: FontWeight.w600, color: Palette.muted),
            ),
            StreamOrientation(landscape: _landscape, onChanged: _turn),
          ],
        ),
      ],
    );
  }

  Widget _button() => BigButton(
    label: widget.info.live ? 'Back to your class' : 'Go live',
    height: 52,
    busy: _starting,
    leading: const Dot(color: Palette.text, size: 8),
    onTap: _preview.live == null ? null : _goLive,
  );
}
