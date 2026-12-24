import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:live_class/screens/attendees_sheet.dart';
import 'package:live_class/screens/coach_grid.dart';
import 'package:live_class/screens/coach_parts.dart';
import 'package:live_class/screens/coach_self.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/coach_actions.dart';
import 'package:live_class/session/devices.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/chat.dart';
import 'package:live_class/ui/chat_messages.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/pills.dart';
import 'package:live_class/ui/sheets.dart';
import 'package:live_class/ui/theme.dart';

/// Turns the phone's screen, and with it the video that is sent.
Future<void> turnScreen({required bool landscape}) =>
    SystemChrome.setPreferredOrientations(
      landscape
          ? [DeviceOrientation.landscapeLeft, DeviceOrientation.landscapeRight]
          : [DeviceOrientation.portraitUp],
    );

/// The class as the coach sees it: everybody, and the chat.
class CoachScreen extends StatelessWidget {
  const CoachScreen({
    required this.session,
    required this.devices,
    required this.chat,
    super.key,
  });

  final ClassSession session;
  final Devices devices;
  final ChatView chat;

  @override
  Widget build(BuildContext context) =>
      MediaQuery.orientationOf(context) == Orientation.landscape
      ? _landscape(context)
      : _portrait(context);

  Widget _portrait(BuildContext context) {
    final media = MediaQuery.of(context);
    final typing = media.viewInsets.bottom > 0;
    return Padding(
      padding: EdgeInsets.fromLTRB(
        12,
        media.padding.top + 14,
        12,
        typing ? media.viewInsets.bottom + 8 : media.padding.bottom + 20,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            spacing: 8,
            children: [
              LivePill(session),
              Expanded(
                child: Text(
                  session.info.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: font(14, weight: FontWeight.w700),
                ),
              ),
              EndButton(onTap: () => _end(context)),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            spacing: 6,
            children: [
              _people(context),
              _turn(landscape: false),
              for (final source in _sources(context)) Expanded(child: source),
            ],
          ),
          const SizedBox(height: 8),
          ClassSummary(session),
          const SizedBox(height: 8),
          Expanded(
            child: Stack(
              fit: StackFit.expand,
              children: [
                CoachGrid(
                  session: session,
                  columns: 2,
                  onTap: () => showAttendees(context, session),
                ),
                // Above the name of whoever is behind it.
                if (_showSelf && !chat.shown)
                  Positioned(right: 8, bottom: 36, child: SelfView(session)),
              ],
            ),
          ),
          if (chat.shown) ...[
            const SizedBox(height: 8),
            Row(
              crossAxisAlignment: CrossAxisAlignment.end,
              spacing: 10,
              children: [
                Expanded(child: _chat()),
                if (_showSelf && !typing) SelfView(session),
              ],
            ),
          ],
          const SizedBox(height: 12),
          Row(
            spacing: 8,
            children: [
              if (chat.shown)
                Expanded(
                  child: MessageInput(session: session, chat: chat),
                )
              else ...[
                ShowChat(chat),
                const Spacer(),
              ],
              ..._controls(Palette.control),
            ],
          ),
        ],
      ),
    );
  }

  /// Before anybody joins, the coach's video is where the members will be.
  bool get _showSelf => session.members.isNotEmpty;

  Widget _chat() => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    spacing: 6,
    children: [
      HideChat(chat),
      ConstrainedBox(
        constraints: const BoxConstraints(maxHeight: 112),
        child: ChatMessages(
          session: session,
          style: ChatStyle.coach,
          onReply: chat.reply,
        ),
      ),
      QuickReplies(session),
    ],
  );

  Widget _landscape(BuildContext context) {
    final media = MediaQuery.of(context);
    final workout = session.workout;
    return Padding(
      padding: EdgeInsets.only(
        left: media.padding.left,
        right: media.padding.right,
        top: media.padding.top,
      ),
      child: Column(
        children: [
          Container(
            height: 52,
            padding: const EdgeInsets.symmetric(horizontal: 12),
            decoration: const BoxDecoration(
              border: Border(bottom: BorderSide(color: Color(0x12FFFFFF))),
            ),
            child: Row(
              spacing: 8,
              children: [
                LivePill(session),
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        session.info.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: font(13, weight: FontWeight.w700),
                      ),
                      Text(
                        'Set ${workout.set} of ${workout.sets} · '
                        '${workout.target} reps · average ${session.averageReps}',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: font(11, color: Palette.muted, num: true),
                      ),
                    ],
                  ),
                ),
                _people(context),
                _turn(landscape: true),
                for (final source in _sources(context))
                  SizedBox(width: 124, child: source),
                EndButton(onTap: () => _end(context)),
              ],
            ),
          ),
          Expanded(
            child: Row(
              children: [
                Expanded(child: _landscapeGrid(context)),
                if (chat.shown) _panel(media),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Widget _landscapeGrid(BuildContext context) => LayoutBuilder(
    builder: (context, box) => Stack(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 10, 12, 0),
          child: CoachGrid(
            session: session,
            columns: chat.shown ? 3 : 4,
            // Two rows above the floating buttons.
            tileHeight: ((box.maxHeight - 10 - 66 - 8) / 2).clamp(96, 240),
            bottom: 66,
            onTap: () => showAttendees(context, session),
          ),
        ),
        if (_showSelf)
          Positioned(right: 12, bottom: 6, child: SelfView(session)),
        Align(
          alignment: Alignment.bottomCenter,
          child: Padding(
            padding: const EdgeInsets.only(bottom: 10),
            child: Glass(
              padding: const EdgeInsets.all(5),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                spacing: 6,
                children: [
                  ChatToggle(chat),
                  ..._controls(const Color(0x1FFFFFFF)),
                  CountButton(session, height: 44),
                ],
              ),
            ),
          ),
        ),
      ],
    ),
  );

  Widget _panel(MediaQueryData media) => Container(
    width: 180,
    padding: EdgeInsets.fromLTRB(
      8,
      8,
      8,
      media.viewInsets.bottom > 0
          ? media.viewInsets.bottom + 6
          : media.padding.bottom + 10,
    ),
    decoration: const BoxDecoration(
      border: Border(left: BorderSide(color: Color(0x12FFFFFF))),
    ),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 6,
      children: [
        Expanded(
          child: Align(
            alignment: Alignment.bottomCenter,
            child: ChatMessages(
              session: session,
              style: ChatStyle.coachSmall,
              onReply: chat.reply,
            ),
          ),
        ),
        if (media.viewInsets.bottom == 0) QuickReplies(session, small: true),
        MessageInput(session: session, chat: chat, redSend: true, height: 36),
      ],
    ),
  );

  Widget _people(BuildContext context) => TopButton(
    label: '${session.members.length} attendees. Open members list',
    onTap: () => showAttendees(context, session),
    children: [
      const AppIcon(AppIcons.eye, size: 14),
      Text(
        '${session.members.length}',
        style: font(12, weight: FontWeight.w600, num: true),
      ),
      const AppIcon(AppIcons.right, size: 12, color: Palette.muted),
    ],
  );

  Widget _turn({required bool landscape}) => TopButton(
    label:
        'Orientation: ${landscape ? 'landscape' : 'portrait'}. Tap to rotate',
    onTap: () => turnScreen(landscape: !landscape),
    children: [
      AppIcon(landscape ? AppIcons.landscape : AppIcons.portrait, size: 14),
    ],
  );

  List<Widget> _sources(BuildContext context) {
    final camera = devices.camera;
    final cameraName = camera == null ? 'Camera' : devices.nameOf(camera);
    final micName = devices.microphone?.label ?? 'Microphone';
    return [
      SourceButton(
        icon: AppIcons.camera,
        label: 'Camera input: $cameraName',
        text: cameraName,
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
        label: 'Audio input: $micName',
        text: micName,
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

  List<Widget> _controls(Color quiet) => [
    RoundButton(
      icon: session.microphoneOn ? AppIcons.mic : AppIcons.micOff,
      label: session.microphoneOn
          ? 'Mute your microphone'
          : 'Unmute your microphone',
      color: session.microphoneOn ? quiet : Palette.red,
      onTap: () => session.toggleMicrophone(devices.pickedMicrophone),
    ),
    RoundButton(
      icon: session.cameraOn ? AppIcons.camera : AppIcons.cameraOff,
      label: session.cameraOn ? 'Turn camera off' : 'Turn camera on',
      color: session.cameraOn ? quiet : Palette.red,
      onTap: () => session.toggleCamera(devices.options),
    ),
    RoundButton(
      icon: AppIcons.muteAll,
      label: session.allMuted
          ? 'Ask all attendees to unmute'
          : 'Mute all attendees',
      color: session.allMuted ? Palette.red : quiet,
      onTap: session.toggleAllMuted,
    ),
  ];

  Future<void> _end(BuildContext context) async {
    final yes = await confirm(
      context,
      title: 'End the class?',
      text:
          'It ends for everybody. The next one starts from the list of classes.',
      yes: 'End the class',
    );
    if (yes) await session.endClass();
  }
}
