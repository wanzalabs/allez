import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:live_class/session/backend.dart';
import 'package:live_class/session/device_id.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/session/workout.dart';
import 'package:allez/allez.dart';

/// Why a class is over for this person.
enum ClassEnd {
  /// The coach ended it.
  ended,

  /// The coach removed this person.
  removed,

  /// The connection didn't come back.
  lost,
}

/// One live class: the room, and what this app adds to it. Listeners hear
/// about every change; the coach's count has its own listenable, because it
/// follows the video.
class ClassSession extends ChangeNotifier {
  ClassSession(this.info, this.room, this._backend) {
    room.state.addListener(_onState);
    room.local.camera.addListener(notifyListeners);
    room.data.latest('reps').addListener(notifyListeners);
    _listening = [
      room.events.listen(_onEvent),
      // Listening is what makes the server send the samples.
      room.data.samples('reps').listen((_) {}),
      room.data.samples('count').listen((_) {}),
    ];
    _frames = Timer.periodic(
      const Duration(milliseconds: 100),
      (_) => unawaited(_readCount()),
    );
    _onState();
  }

  /// Goes into the class.
  static Future<ClassSession> join(Backend backend, ClassInfo info) async {
    final (:url, token: _) = await backend.access(info.id);
    final room = await LiveRoom.connect(
      url: url,
      // Called for every connection: a token doesn't last forever.
      tokenProvider: () async => (await backend.access(info.id)).token,
      options: RoomOptions(
        deviceId: await deviceId(),
        background: BackgroundOptions(title: info.title),
      ),
    );
    return ClassSession(info, room, backend);
  }

  final ClassInfo info;
  final Backend _backend;
  final LiveRoom room;

  /// The rep the coach is at, for the video frame on screen now.
  final coachRep = ValueNotifier<int>(0);

  /// Short messages for the person, such as "The coach muted you".
  Stream<String> get notices => _notices.stream;

  void tell(String notice) {
    if (!_disposed) _notices.add(notice);
  }

  /// Who asks this person to unmute, until it is answered.
  String? askedToUnmute;

  final _notices = StreamController<String>.broadcast();
  late final List<StreamSubscription<void>> _listening;
  late final Timer _frames;
  DataPublisher? _countOut;
  DataPublisher? _repsOut;
  final _names = <String, String>{};
  var _myReps = 0;
  var _set = 1;
  var _readingCount = false;
  var _disposed = false;

  /// Set once the class is over for this person.
  ClassEnd? end;
  Duration? _lasted;

  // ---- People ------------------------------------------------------------

  RoomState get state => room.state.value;

  LiveParticipant? get self => state.participants[state.selfId];

  bool get isCoach => self?.role == LiveRole.host;

  /// On camera, or allowed to be. The others only watch.
  bool get isTraining => self?.role == LiveRole.cohost;

  bool get isReconnecting =>
      end == null && state.connection == LiveConnectionState.reconnecting;

  /// Everyone but the coach, in the order they came.
  List<LiveParticipant> get members =>
      state.participants.values.where((p) => p.role != LiveRole.host).toList()
        ..sort((a, b) => a.index.compareTo(b.index));

  /// The members who are on camera, or may be.
  List<LiveParticipant> get trainees =>
      members.where((m) => m.role == LiveRole.cohost).toList();

  /// The name of [userId], also when they left. A message from before we
  /// came can be from someone the room never told us about: then the
  /// backend knows.
  String nameOf(String userId) {
    final name = _names[userId];
    if (name == null) unawaited(_lookUp(userId));
    return name ?? '…';
  }

  Future<void> _lookUp(String userId) async {
    _names[userId] = '…'; // ask once
    try {
      _names[userId] = await _backend.nameOf(userId);
    } on BackendException {
      _names[userId] = 'Someone who left';
    }
    _changed();
  }

  /// How long the class is live.
  Duration get liveFor =>
      room.clock.now().difference(state.startedAt ?? room.clock.now());

  /// How long it was live, once it is over.
  Duration get lasted => _lasted ?? liveFor;

  /// The coach asks this person to go on camera.
  LiveInvite? get invitation => state.invites.values
      .where((i) => i.kind == LiveInviteKind.invite && i.to == state.selfId)
      .firstOrNull;

  /// The camera of [userId] while it is on.
  LiveTrack? cameraOf(String? userId) => _track(userId, 'camera');

  bool isMuted(String userId) => _track(userId, 'microphone') == null;

  LiveTrack? _track(String? userId, String source) => state.tracks.values
      .where((t) => t.ownerId == userId && t.source == source && !t.paused)
      .firstOrNull;

  bool get cameraOn => room.local.cameraEnabled;

  bool get microphoneOn => room.local.microphoneEnabled;

  // ---- Workout -----------------------------------------------------------

  Workout get workout => Workout.fromJson(room.shared[Workout.key]?.value);

  /// How long the rest still is; null when there is none.
  Duration? get rest => workout.restAt(room.clock.now());

  /// The reps of [userId] in this set.
  int repsOf(String userId) {
    if (userId == state.selfId) return _myReps;
    return _count(room.data.latest('reps').value[userId], 'reps');
  }

  /// The average over everyone who trains.
  int get averageReps {
    final training = trainees;
    if (training.isEmpty) return 0;
    final sum = training.fold(0, (n, m) => n + repsOf(m.id));
    return (sum / training.length).round();
  }

  /// A sample from another set doesn't count for this one.
  int _count(DataSample? sample, String field) => switch (sample?.payload) {
    {'set': final num set} && final Map<Object?, Object?> p
        when set == workout.set =>
      (p[field] as num?)?.toInt() ?? 0,
    _ => 0,
  };

  /// A member did one more.
  Future<void> addRep() => attempt(() async {
    _myReps++;
    notifyListeners();
    final out = _repsOut ??= await room.data.publish('reps');
    await out.send({'set': workout.set, 'reps': _myReps});
  });

  /// The coach counts one more.
  Future<void> countRep() => attempt(() async {
    coachRep.value++;
    final out = _countOut ??= await room.data.publish('count');
    await out.send({'set': workout.set, 'rep': coachRep.value});
  });

  /// The number that belongs to the video on screen, not the newest one:
  /// the video takes longer to arrive than a small number.
  Future<void> _readCount() async {
    final coach = this.coach;
    if (_readingCount || coach == null || isCoach) return;
    _readingCount = true;
    try {
      final camera = cameraOf(coach.id);
      final samples = camera == null
          ? room.data.latest('count').value
          : await room.data.atFrame('count', camera.id);
      if (!_disposed) coachRep.value = _count(samples[coach.id], 'rep');
    } on AllezException {
      // Reconnecting: keep the last number.
    } finally {
      _readingCount = false;
    }
  }

  // ---- Camera and microphone ---------------------------------------------

  /// Goes on camera: with what is on in [preview], or else with the camera
  /// that is chosen in [options], muted.
  Future<void> startTraining({
    LivePreview? preview,
    CameraOptions options = const CameraOptions(),
  }) async {
    if (!isTraining && !isCoach) {
      final changed = Completer<void>();
      final events = room.events.listen((e) {
        if (changed.isCompleted) return;
        if (e is RoleChanged && isTraining) changed.complete();
        if (e is InviteUpdated && e.status == LiveInviteStatus.failed) {
          changed.completeError(const ClassFullException());
        }
      });
      try {
        await room.cohost.request();
        if (!isTraining) {
          await changed.future.timeout(
            const Duration(seconds: 10),
            onTimeout: () => throw const ClassFullException(),
          );
        }
      } finally {
        await events.cancel();
      }
    }
    if (preview != null) {
      await room.local.publishPreview(preview);
    } else {
      await attempt(() => room.local.publishCamera(options));
    }
    _changed();
  }

  /// Says yes to the coach's [invitation], and goes on camera.
  Future<void> accept(LiveInvite invite, CameraOptions options) =>
      attempt(() async {
        final status = await room.cohost.accept(invite.id);
        if (status != LiveInviteStatus.accepted) {
          tell('The class is full');
          return;
        }
        await room.local.publishCamera(options);
      });

  Future<void> refuse(LiveInvite invite) =>
      attempt(() => room.cohost.refuse(invite.id));

  /// Goes back to watching. The server stops the camera and microphone.
  Future<void> stopTraining() => attempt(room.cohost.stepDown);

  Future<void> useCamera(LiveCamera camera) => attempt(() async {
    if (room.local.camera.value != null) await room.local.switchCamera(camera);
  });

  Future<void> useMicrophone(LiveMicrophone microphone) => attempt(() async {
    if (room.local.publishedSources.value.contains('microphone')) {
      await room.local.selectMicrophone(microphone);
    }
  });

  Future<void> toggleCamera(CameraOptions options) => attempt(() async {
    if (room.local.camera.value == null) {
      await room.local.publishCamera(options);
    } else {
      await room.local.setCameraEnabled(enabled: !cameraOn);
    }
  });

  /// Turns the microphone on or off. [chosen] is the one to open, if the
  /// person picked one.
  Future<void> toggleMicrophone([LiveMicrophone? chosen]) => attempt(() async {
    if (room.local.publishedSources.value.contains('microphone')) {
      await room.local.setMicrophoneEnabled(enabled: !microphoneOn);
      return;
    }
    await room.local.publishMicrophone();
    if (chosen != null) await room.local.selectMicrophone(chosen);
    // Muted by the coach before it was ever on, it starts muted.
    if (!microphoneOn) await room.local.setMicrophoneEnabled(enabled: true);
  });

  // ---- Chat --------------------------------------------------------------

  Future<void> send(String text, {LiveChatMessage? replyTo}) => attempt(
    () =>
        room.chat.send(text, replyTo: replyTo?.id, mentions: [?replyTo?.from]),
  );

  // ---- Changes -----------------------------------------------------------

  void _onState() {
    for (final p in state.participants.values) {
      _names[p.id] = p.name;
    }
    final set = workout.set;
    if (set != _set) {
      _set = set;
      _myReps = 0;
      if (isCoach) coachRep.value = 0;
    }
    _changed();
  }

  void _onEvent(RoomEvent event) {
    switch (event) {
      case Kicked():
        end = ClassEnd.removed;
      case RoomEnded():
        end = ClassEnd.ended;
        _lasted = liveFor;
      case ConnectionStateChanged(state: LiveConnectionState.disconnected):
        end ??= ClassEnd.lost;
      case MutedByModerator(kind: LiveTrackKind.audio):
        askedToUnmute = null;
        tell('The coach muted you. Tap the microphone to talk.');
      case UnmuteAsked(kind: LiveTrackKind.audio, :final by):
        if (!microphoneOn) askedToUnmute = by;
      case UnmuteAllowed(kind: LiveTrackKind.audio):
        tell('You can turn your microphone on');
      default:
    }
    _changed();
  }

  void _changed() {
    if (!_disposed) notifyListeners();
  }

  /// Runs something the person asked for, and tells them if it fails.
  Future<void> attempt(Future<void> Function() action) async {
    try {
      await action();
    } on ServerException catch (e) {
      tell(
        e.reason == 'muted_by_moderator'
            ? 'The coach muted you'
            : "That didn't work. Try again.",
      );
    } on MediaDeviceException catch (e) {
      tell(
        e.denied
            ? "Allow it in your phone's settings"
            : "That device doesn't work now",
      );
    } on AllezException {
      if (end == null) tell('No connection. Try again.');
    }
    _changed();
  }

  @override
  void dispose() {
    _disposed = true;
    _frames.cancel();
    for (final s in _listening) {
      unawaited(s.cancel());
    }
    room.state.removeListener(_onState);
    room.local.camera.removeListener(notifyListeners);
    room.data.latest('reps').removeListener(notifyListeners);
    unawaited(_notices.close());
    unawaited(room.disconnect());
    super.dispose();
  }
}

/// Everyone who may be on camera already is.
class ClassFullException implements Exception {
  const ClassFullException();
}
