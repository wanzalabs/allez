import 'package:flutter/material.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/person_video.dart';
import 'package:live_class/ui/theme.dart';

/// The coach's own video, small: what the members see.
class SelfView extends StatelessWidget {
  const SelfView(this.session, {super.key});

  final ClassSession session;

  @override
  Widget build(BuildContext context) {
    final self = session.self;
    if (self == null) return const SizedBox.shrink();
    final radius = BorderRadius.circular(12);
    // As the phone is held, so is the video.
    final lies = MediaQuery.orientationOf(context) == Orientation.landscape;
    return Semantics(
      label: session.cameraOn ? 'Your video' : 'Your camera is off',
      child: Container(
        width: lies ? 96 : 68,
        height: lies ? 54 : 90,
        foregroundDecoration: BoxDecoration(
          borderRadius: radius,
          border: Border.all(color: Palette.red, width: 2),
        ),
        child: ClipRRect(
          borderRadius: radius,
          child: Stack(
            fit: StackFit.expand,
            children: [
              PersonVideo(
                session: session,
                person: self,
                avatarSize: 30,
                label: false,
              ),
              Align(
                alignment: Alignment.bottomCenter,
                child: Container(
                  color: const Color(0x8C000000),
                  padding: const EdgeInsets.symmetric(
                    horizontal: 5,
                    vertical: 2,
                  ),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          'You',
                          style: font(10, weight: FontWeight.w600),
                        ),
                      ),
                      if (!session.microphoneOn)
                        const AppIcon(
                          AppIcons.micOff,
                          size: 12,
                          color: Palette.redText,
                        ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Nobody joined yet: the coach sees their own video, large.
class NobodyYet extends StatelessWidget {
  const NobodyYet(this.session, {super.key});

  final ClassSession session;

  @override
  Widget build(BuildContext context) => ClipRRect(
    borderRadius: BorderRadius.circular(14),
    child: Stack(
      fit: StackFit.expand,
      children: [
        if (session.self case final self?)
          PersonVideo(session: session, person: self, avatarSize: 64),
        Align(
          alignment: Alignment.bottomCenter,
          child: Container(
            width: double.infinity,
            padding: const EdgeInsets.fromLTRB(12, 32, 12, 14),
            decoration: const BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: [Color(0x00000000), Color(0xBF000000)],
              ),
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              spacing: 2,
              children: [
                Text("You're live", style: font(16, weight: FontWeight.w700)),
                Text(
                  'People appear here when they join.',
                  style: font(13, color: Palette.soft),
                ),
              ],
            ),
          ),
        ),
      ],
    ),
  );
}
