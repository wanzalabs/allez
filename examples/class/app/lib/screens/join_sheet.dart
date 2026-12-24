import 'dart:async';

import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/devices.dart';
import 'package:live_class/session/preview.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/person_video.dart';
import 'package:live_class/ui/pills.dart';
import 'package:live_class/ui/sheets.dart';
import 'package:live_class/ui/switch_row.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// Before joining: the class goes on behind, and the member checks their
/// camera.
class JoinScreen extends StatefulWidget {
  const JoinScreen({
    required this.session,
    required this.devices,
    required this.onJoin,
    required this.onWatch,
    required this.onClose,
    super.key,
  });

  final ClassSession session;
  final Devices devices;

  /// Goes on camera with the preview; false if that didn't work.
  final Future<bool> Function(LivePreview preview) onJoin;
  final VoidCallback onWatch;
  final VoidCallback onClose;

  @override
  State<JoinScreen> createState() => _JoinScreenState();
}

class _JoinScreenState extends State<JoinScreen> {
  // Members start muted: the microphone isn't even opened.
  late final _preview = Preview(widget.devices, microphone: false);
  var _joining = false;

  @override
  void dispose() {
    _preview.dispose();
    super.dispose();
  }

  Future<void> _join() async {
    final live = _preview.live;
    if (live == null) return;
    setState(() => _joining = true);
    final joined = await widget.onJoin(live);
    if (mounted && !joined) setState(() => _joining = false);
  }

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: [
      BigVideo(session: widget.session),
      const ColoredBox(color: Color(0x73000000)),
      Positioned(
        left: 12,
        right: 12,
        top: MediaQuery.paddingOf(context).top + 14,
        child: Row(
          spacing: 8,
          children: [
            LivePill(widget.session),
            CountPill('${widget.session.trainees.length} training'),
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
      ),
      Align(
        alignment: Alignment.bottomCenter,
        child: SheetFrame(
          child: ListenableBuilder(
            listenable: Listenable.merge([_preview, widget.devices]),
            builder: (context, _) => _sheet(context),
          ),
        ),
      ),
    ],
  );

  Widget _sheet(BuildContext context) {
    final info = widget.session.info;
    final devices = widget.devices;
    final camera = devices.camera;
    final coach = widget.session.coach?.name ?? info.coach;
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(20, 14, 20, 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          ClassTitle('COACH $coach · ${info.minutes} MIN', info.title),
          const SizedBox(height: 14),
          SizedBox(
            height: 128,
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: 12,
              children: [
                _PreviewBox(_preview),
                Expanded(
                  child: Column(
                    spacing: 8,
                    children: [
                      SwitchRow(
                        icon: _preview.cameraOn
                            ? AppIcons.camera
                            : AppIcons.cameraOff,
                        iconColor: _preview.cameraOn
                            ? Palette.green
                            : Palette.muted,
                        label: _preview.cameraOn ? 'Camera on' : 'Camera off',
                        on: _preview.cameraOn,
                        onTap: () => _preview.setCamera(on: !_preview.cameraOn),
                      ),
                      SwitchRow(
                        icon: _preview.microphoneOn
                            ? AppIcons.mic
                            : AppIcons.micOff,
                        iconColor: _preview.microphoneOn
                            ? Palette.green
                            : Palette.muted,
                        label: 'Join muted',
                        on: !_preview.microphoneOn,
                        onTap: () =>
                            _preview.setMicrophone(on: !_preview.microphoneOn),
                      ),
                      const Spacer(),
                      if (_preview.denied)
                        Text(
                          "Allow the camera and microphone in your phone's settings.",
                          style: font(11, color: Palette.redText),
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 10),
          Row(
            spacing: 8,
            children: [
              Expanded(
                child: SourceButton(
                  icon: AppIcons.camera,
                  label:
                      'Camera: ${camera == null ? 'none' : devices.nameOf(camera)}',
                  text: camera == null ? 'Camera' : devices.nameOf(camera),
                  on: false,
                  border: true,
                  height: 38,
                  onTap: () async {
                    final picked = await pickCamera(context, devices);
                    if (picked != null) unawaited(_preview.useCamera(picked));
                  },
                ),
              ),
              Expanded(
                child: SourceButton(
                  icon: AppIcons.mic,
                  label: 'Microphone: ${devices.microphone?.label ?? 'none'}',
                  text: devices.microphone?.label ?? 'Microphone',
                  on: false,
                  border: true,
                  height: 38,
                  onTap: () async {
                    final picked = await pickMicrophone(context, devices);
                    if (picked != null) {
                      unawaited(_preview.useMicrophone(picked));
                    }
                  },
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          Row(
            spacing: 10,
            children: [
              BigButton(
                label: 'Watch only',
                primary: false,
                onTap: widget.onWatch,
              ),
              Expanded(
                child: BigButton(
                  label: 'Join the class',
                  leading: const AppIcon(AppIcons.camera),
                  busy: _joining,
                  onTap: _preview.live == null ? null : _join,
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _PreviewBox extends StatelessWidget {
  const _PreviewBox(this.preview);

  final Preview preview;

  @override
  Widget build(BuildContext context) {
    final live = preview.live;
    final stream = live?.camera.value;
    return ClipRRect(
      borderRadius: BorderRadius.circular(14),
      child: SizedBox(
        width: 96,
        child: Stack(
          fit: StackFit.expand,
          children: [
            const ColoredBox(
              color: Palette.field,
              child: Center(
                child: AppIcon(
                  AppIcons.cameraOff,
                  size: 22,
                  color: Palette.muted,
                ),
              ),
            ),
            if (stream != null)
              LiveVideoView(
                stream,
                mirror: live!.cameraFacesFront,
                cover: true,
              ),
            Positioned(
              left: 6,
              top: 6,
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                decoration: BoxDecoration(
                  color: const Color(0x8C000000),
                  borderRadius: BorderRadius.circular(6),
                ),
                child: Text(
                  'Preview',
                  style: font(10, weight: FontWeight.w600),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
