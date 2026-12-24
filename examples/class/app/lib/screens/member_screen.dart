import 'package:flutter/material.dart';
import 'package:live_class/screens/member_parts.dart';
import 'package:live_class/screens/member_rail.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/devices.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/chat.dart';
import 'package:live_class/ui/chat_messages.dart';
import 'package:live_class/ui/chat_panel.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/person_video.dart';
import 'package:live_class/ui/pills.dart';
import 'package:live_class/ui/reps.dart';
import 'package:live_class/ui/sheets.dart';
import 'package:live_class/ui/theme.dart';

/// The class as a member sees it, training or only watching.
class MemberScreen extends StatelessWidget {
  const MemberScreen({
    required this.session,
    required this.devices,
    required this.chat,
    required this.joining,
    required this.onJoin,
    required this.onLeave,
    super.key,
  });

  final ClassSession session;
  final Devices devices;
  final ChatView chat;

  /// "Join the class" was tapped, and isn't done yet.
  final bool joining;
  final VoidCallback onJoin;
  final VoidCallback onLeave;

  @override
  Widget build(BuildContext context) =>
      MediaQuery.orientationOf(context) == Orientation.landscape
      ? _landscape(context)
      : _portrait(context);

  /// What is at the top of a phone held upright ends here.
  static const _aboveScreen = 320.0;

  /// How far the keyboard, or else the edge of the phone, comes up.
  double _bottom(BuildContext context, double gap) {
    final media = MediaQuery.of(context);
    return media.viewInsets.bottom > 0
        ? media.viewInsets.bottom + 8
        : media.padding.bottom + gap;
  }

  Widget _portrait(BuildContext context) {
    final top = MediaQuery.paddingOf(context).top;
    final typing = MediaQuery.viewInsetsOf(context).bottom > 0;
    final training = session.isTraining;
    final screen = MediaQuery.sizeOf(context).height;
    final sharing = session.sharedScreen != null;
    return Stack(
      fit: StackFit.expand,
      children: [
        if (sharing)
          // Below the counts and the people, so that nothing covers it.
          Positioned(
            left: 0,
            right: 0,
            top: top + _aboveScreen,
            height: MediaQuery.sizeOf(context).width * 10 / 16,
            child: BigVideo(session: session),
          )
        else
          BigVideo(session: session),
        const Shade(top: 220, bottom: 320),
        Positioned(
          left: 12,
          right: 12,
          top: top + 14,
          child: Row(
            spacing: 8,
            children: [
              Expanded(child: CoachPill(session)),
              LivePill(session),
              CountPill('${session.members.length}'),
              Close(onLeave),
            ],
          ),
        ),
        if (training)
          Positioned(
            left: 12,
            right: 12,
            top: top + 64,
            child: Row(
              spacing: 6,
              children: [
                for (final source in _sources(context, names: true))
                  Expanded(child: source),
              ],
            ),
          )
        else
          Positioned(
            top: top + 66,
            left: 12,
            right: 12,
            child: const WatchingOnly(),
          ),
        Positioned(
          left: 96,
          right: 88,
          top: top + 108,
          child: StageName(session),
        ),
        if (training)
          Positioned(
            left: 12,
            top: top + 108,
            width: 76,
            child: _metrics(false),
          ),
        Positioned(
          right: 12,
          top: top + 108,
          bottom: sharing
              ? screen - top - _aboveScreen + 8
              : training
              ? 150
              : 190,
          child: Align(
            alignment: Alignment.topRight,
            child: MemberRail(session),
          ),
        ),
        Positioned(
          left: 12,
          right: 12,
          bottom: _bottom(context, 20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              if (chat.shown) ...[
                HideChat(chat),
                const SizedBox(height: 8),
                ConstrainedBox(
                  constraints: BoxConstraints(
                    maxWidth: 290,
                    maxHeight: screen * (typing ? .22 : .28),
                  ),
                  child: ChatMessages(
                    session: session,
                    style: ChatStyle.overlay,
                  ),
                ),
                const SizedBox(height: 14),
              ],
              Row(
                spacing: 8,
                children: [
                  if (chat.shown)
                    Expanded(
                      child: MessageInput(
                        session: session,
                        chat: chat,
                        glass: true,
                        redSend: !training,
                      ),
                    )
                  else ...[
                    ShowChat(chat, glass: true),
                    const Spacer(),
                  ],
                  if (training) ..._controls(glass: true),
                ],
              ),
              if (!training && !typing) ...[
                const SizedBox(height: 12),
                SizedBox(
                  width: double.infinity,
                  child: JoinButton(joining: joining, onTap: onJoin),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }

  Widget _landscape(BuildContext context) {
    final training = session.isTraining;
    final padding = MediaQuery.paddingOf(context);
    return Row(
      children: [
        Expanded(
          child: Stack(
            fit: StackFit.expand,
            children: [
              if (session.sharedScreen != null)
                // Between what floats over the edges.
                Positioned(
                  left: padding.left + 92,
                  right: 76,
                  top: padding.top + 94,
                  bottom: padding.bottom + 74,
                  child: BigVideo(session: session),
                )
              else
                BigVideo(session: session),
              const Shade(top: 110, bottom: 0),
              Positioned(
                left: padding.left + 12,
                top: padding.top + 12,
                right: training ? 170 : 60,
                child: Row(
                  spacing: 8,
                  children: [
                    Flexible(child: CoachPill(session, compact: true)),
                    LivePill(session),
                    CountPill('${session.members.length}'),
                  ],
                ),
              ),
              if (training)
                Positioned(
                  left: padding.left + 12,
                  top: padding.top + 60,
                  width: 72,
                  child: _metrics(true),
                )
              else
                Positioned(
                  left: 0,
                  right: 0,
                  top: padding.top + 60,
                  child: const WatchingOnly(),
                ),
              Positioned(
                left: padding.left + 92,
                right: 76,
                top: padding.top + (training ? 60 : 94),
                child: StageName(session),
              ),
              Positioned(
                right: 10,
                top: padding.top + 12,
                child: Row(
                  spacing: 6,
                  children: [
                    if (training) ..._sources(context, names: false),
                    Close(onLeave),
                  ],
                ),
              ),
              Positioned(
                right: 10,
                top: padding.top + 58,
                bottom: padding.bottom + 12,
                child: Align(
                  alignment: Alignment.topRight,
                  child: MemberRail(session, compact: true),
                ),
              ),
              Positioned(
                left: 0,
                right: 0,
                bottom: padding.bottom + 12,
                child: Center(
                  child: Glass(
                    padding: const EdgeInsets.all(5),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      spacing: 6,
                      children: [
                        ChatToggle(chat),
                        if (training)
                          ..._controls(glass: false)
                        else
                          JoinButton(
                            joining: joining,
                            onTap: onJoin,
                            height: 44,
                          ),
                      ],
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
        if (chat.shown)
          ChatPanel(session: session, chat: chat, bottom: _bottom(context, 12)),
      ],
    );
  }

  Widget _metrics(bool compact) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    spacing: compact ? 6 : 8,
    children: [
      MyReps(session, compact: compact),
      CoachCount(session, compact: compact),
    ],
  );

  List<Widget> _sources(BuildContext context, {required bool names}) {
    final camera = devices.camera;
    final cameraName = camera == null ? 'Camera' : devices.nameOf(camera);
    final micName = devices.microphone?.label ?? 'Microphone';
    return [
      SourceButton(
        icon: AppIcons.camera,
        label: 'Camera: $cameraName',
        text: names ? cameraName : null,
        glass: true,
        height: names ? 32 : 36,
        on: session.cameraOn,
        onTap: () async {
          final picked = await pickCamera(context, devices);
          if (picked == null) return;
          devices.useCamera(picked);
          await session.useCamera(picked);
        },
      ),
      SourceButton(
        icon: AppIcons.mic,
        label: 'Microphone: $micName',
        text: names ? micName : null,
        glass: true,
        height: names ? 32 : 36,
        on: session.microphoneOn,
        onTap: () async {
          final picked = await pickMicrophone(context, devices);
          if (picked == null) return;
          devices.useMicrophone(picked);
          await session.useMicrophone(picked);
        },
      ),
    ];
  }

  List<Widget> _controls({required bool glass}) {
    final quiet = glass ? const Color(0x940C0C0E) : const Color(0x1FFFFFFF);
    return [
      RoundButton(
        icon: session.microphoneOn ? AppIcons.mic : AppIcons.micOff,
        label: session.microphoneOn ? 'Mute microphone' : 'Unmute microphone',
        color: session.microphoneOn ? quiet : Palette.red,
        onTap: () => session.toggleMicrophone(devices.pickedMicrophone),
      ),
      RoundButton(
        icon: session.cameraOn ? AppIcons.camera : AppIcons.cameraOff,
        label: session.cameraOn ? 'Turn camera off' : 'Turn camera on',
        color: session.cameraOn ? quiet : Palette.red,
        onTap: () => session.toggleCamera(devices.options),
      ),
    ];
  }
}
