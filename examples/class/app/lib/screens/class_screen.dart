import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:live_class/screens/class_over.dart';
import 'package:live_class/screens/coach_screen.dart';
import 'package:live_class/screens/go_live_screen.dart';
import 'package:live_class/screens/join_sheet.dart';
import 'package:live_class/screens/member_screen.dart';
import 'package:live_class/session/backend.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/devices.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/chat.dart';
import 'package:live_class/ui/sheets.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// One class, from the camera check to the end. It decides which screen is
/// on, and holds what they share.
class ClassScreen extends StatefulWidget {
  const ClassScreen({required this.backend, required this.info, super.key});

  final Backend backend;
  final ClassInfo info;

  @override
  State<ClassScreen> createState() => _ClassScreenState();
}

class _ClassScreenState extends State<ClassScreen> {
  late final _coach = widget.backend.user!.coach;
  // The coach films themselves from a distance, with the better camera.
  late final _devices = Devices(frontFacing: !_coach);
  ClassSession? _session;
  ChatView? _chat;
  StreamSubscription<String>? _notices;

  /// The member checks their camera first.
  var _checking = true;
  var _joining = false;
  String? _error;
  String? _asked;

  /// The question to unmute is on screen.
  var _unmuting = false;

  @override
  void initState() {
    super.initState();
    unawaited(turnScreen(landscape: false));
    if (!_coach) unawaited(_enter());
  }

  /// A phone that lies is low: the class gets all of it.
  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final lies = MediaQuery.orientationOf(context) == Orientation.landscape;
    unawaited(
      lies
          ? SystemChrome.setEnabledSystemUIMode(
              SystemUiMode.manual,
              overlays: [SystemUiOverlay.bottom],
            )
          : SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge),
    );
  }

  @override
  void dispose() {
    unawaited(SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge));
    unawaited(turnScreen(landscape: false));
    unawaited(_notices?.cancel());
    _session?.removeListener(_onSession);
    _chat?.dispose();
    _session?.dispose();
    _devices.dispose();
    super.dispose();
  }

  /// Goes into the room. False, with [_error] set, if that fails.
  Future<bool> _enter() async {
    setState(() => _error = null);
    try {
      final session = await ClassSession.join(widget.backend, widget.info);
      if (!mounted) {
        session.dispose();
        return false;
      }
      session.addListener(_onSession);
      _notices = session.notices.listen(_say);
      setState(() {
        _session = session;
        _chat = ChatView(session);
      });
      return true;
    } on BackendException catch (e) {
      _fail(e.message);
    } on ServerException catch (e) {
      _fail(
        e.reason == 'banned'
            ? "You were removed from this class. You can't come back yet."
            : "This class isn't open now.",
      );
    } on AllezException {
      _fail("Can't reach the live server. Check your connection.");
    }
    return false;
  }

  void _fail(String message) {
    if (mounted) setState(() => _error = message);
  }

  void _onSession() {
    final session = _session;
    if (session == null || !mounted) return;
    if (session.end != null) {
      // Whatever is open belongs to a class that is over.
      Navigator.of(context).popUntil((r) => r == ModalRoute.of(context));
      unawaited(turnScreen(landscape: false));
    }
    final invite = session.invitation;
    if (invite != null && invite.id != _asked && !_checking) {
      _asked = invite.id;
      unawaited(_answer(session, invite));
    }
    if (session.askedToUnmute case final by? when !_unmuting && !_checking) {
      unawaited(_answerUnmute(session, by));
    }
  }

  /// Only the person themselves can turn their microphone on.
  Future<void> _answerUnmute(ClassSession session, String by) async {
    _unmuting = true;
    final yes = await showPanel<bool>(
      context,
      (context) => Question(
        title: 'Unmute your microphone?',
        text: '${session.nameOf(by)} asks you to. Everyone will hear you.',
        answers: [
          BigButton(label: 'Unmute', onTap: () => Navigator.pop(context, true)),
          QuietButton('Stay muted', onTap: () => Navigator.pop(context, false)),
        ],
      ),
    );
    _unmuting = false;
    session.askedToUnmute = null;
    if (session.end != null || !(yes ?? false) || session.microphoneOn) return;
    await session.toggleMicrophone(_devices.pickedMicrophone);
  }

  Future<void> _answer(ClassSession session, LiveInvite invite) async {
    final yes = await showPanel<bool>(
      context,
      (context) => Question(
        title: 'Turn on your camera?',
        text:
            'Coach ${session.nameOf(invite.from)} invites you to join the '
            'class on camera. Your mic stays off.',
        answers: [
          BigButton(
            label: 'Join on camera',
            onTap: () => Navigator.pop(context, true),
          ),
          QuietButton('Not now', onTap: () => Navigator.pop(context, false)),
        ],
      ),
    );
    if (session.end != null) return;
    await (yes ?? false
        ? session.accept(invite, _devices.options)
        : session.refuse(invite));
  }

  void _say(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: Text(message, style: font(13, weight: FontWeight.w600)),
          backgroundColor: Palette.avatar,
          behavior: SnackBarBehavior.floating,
          dismissDirection: DismissDirection.up,
          duration: const Duration(seconds: 3),
          margin: EdgeInsets.fromLTRB(
            16,
            0,
            16,
            MediaQuery.sizeOf(context).height * .72,
          ),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(12),
          ),
        ),
      );
  }

  // ---- The member ----------------------------------------------------------

  Future<bool> _train([LivePreview? preview]) async {
    final session = _session!;
    setState(() => _joining = true);
    try {
      await session.startTraining(preview: preview, options: _devices.options);
      _open();
      return true;
    } on ClassFullException {
      _say('Everyone who fits on camera is there already. You can watch.');
    } on AllezException {
      _say("That didn't work. Try again.");
    } finally {
      if (mounted) setState(() => _joining = false);
    }
    return false;
  }

  /// Whoever closed the app while they trained still has their place on
  /// camera: watching gives it back.
  Future<void> _watch() async {
    final session = _session!;
    if (session.isTraining) await session.stopTraining();
    _open();
  }

  /// Shows the class itself. It may be turned.
  void _open() {
    if (!mounted) return;
    setState(() => _checking = false);
    unawaited(SystemChrome.setPreferredOrientations([]));
  }

  Future<void> _leave() async {
    final session = _session!;
    final choice = await askLeave(context, training: session.isTraining);
    if (!mounted) return;
    switch (choice) {
      case LeaveChoice.watch:
        await session.stopTraining();
      case LeaveChoice.leave:
        Navigator.pop(context);
      case null:
    }
  }

  // ---- The coach -----------------------------------------------------------

  Future<bool> _goLive(LivePreview preview, {required bool landscape}) async {
    try {
      await widget.backend.start(widget.info.id);
    } on BackendException catch (e) {
      _say(e.message);
      return false;
    }
    if (!await _enter()) {
      if (_error case final error?) _say(error);
      return false;
    }
    try {
      await _session!.startTraining(preview: preview);
    } on AllezException {
      _say("Your camera didn't start. Turn it on below.");
    }
    if (mounted) {
      setState(() => _checking = false);
      await turnScreen(landscape: landscape);
    }
    return true;
  }

  // ---- What is on ----------------------------------------------------------

  void _close() => Navigator.pop(context);

  @override
  Widget build(BuildContext context) => AnnotatedRegion(
    value: SystemUiOverlayStyle.light,
    child: PopScope(
      canPop: _session == null || _checking || _session!.end != null,
      onPopInvokedWithResult: (popped, _) {
        if (popped || _session == null) return;
        // The back button asks, like the cross. The coach has "End".
        if (!_coach) unawaited(_leave());
      },
      child: Scaffold(
        resizeToAvoidBottomInset: false,
        body: _session == null
            ? _before()
            : ListenableBuilder(
                listenable: Listenable.merge([_session, _devices, _chat]),
                builder: (context, _) => _during(_session!, _chat!),
              ),
      ),
    ),
  );

  Widget _before() {
    if (_coach) return _goLiveScreen();
    return _error == null
        ? const Center(child: CircularProgressIndicator(color: Palette.red))
        : ClassOver(
            title: "You're not in",
            text: _error!,
            onClose: _close,
            onRetry: _enter,
          );
  }

  Widget _goLiveScreen() => GoLiveScreen(
    info: widget.info,
    devices: _devices,
    onGoLive: _goLive,
    onClose: _close,
  );

  Widget _during(ClassSession session, ChatView chat) {
    switch (session.end) {
      case ClassEnd.ended:
        return ClassOver(
          title: 'The class has ended',
          text: _coach
              ? 'It was live for ${clock(session.lasted)}.'
              : 'Thanks for training with Coach ${session.info.coach}.',
          onClose: _close,
        );
      case ClassEnd.removed:
        return ClassOver(
          title: 'You were removed',
          text: 'The coach removed you from this class.',
          onClose: _close,
        );
      case ClassEnd.lost:
        return ClassOver(
          title: 'Connection lost',
          text: 'The class may still be live. Check your connection.',
          onClose: _close,
          onRetry: _again,
        );
      case null:
    }
    if (_checking) {
      return _coach
          ? _goLiveScreen()
          : JoinScreen(
              session: session,
              devices: _devices,
              onJoin: _train,
              onWatch: _watch,
              onClose: _close,
            );
    }
    return Stack(
      fit: StackFit.expand,
      children: [
        if (_coach)
          CoachScreen(session: session, devices: _devices, chat: chat)
        else
          MemberScreen(
            session: session,
            devices: _devices,
            chat: chat,
            joining: _joining,
            onJoin: _train,
            onLeave: _leave,
          ),
        if (session.isReconnecting) const Reconnecting(),
      ],
    );
  }

  /// Comes back after the connection was lost, as somebody new.
  Future<void> _again() async {
    final old = _session;
    unawaited(_notices?.cancel());
    old?.removeListener(_onSession);
    _chat?.dispose();
    setState(() {
      _session = null;
      _chat = null;
      _checking = true;
    });
    old?.dispose();
    if (!_coach) await _enter();
  }
}
