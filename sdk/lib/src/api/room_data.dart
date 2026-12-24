import 'dart:async';
import 'dart:convert';

import 'package:allez/src/api/data_history.dart';
import 'package:allez/src/api/exceptions.dart';
import 'package:allez/src/api/room_port.dart';
import 'package:allez/src/data/cbor.dart';
import 'package:allez/src/media/media_engine.dart';
import 'package:allez/src/protocol/generated/protocol.dart' as wire;
import 'package:allez/src/util/logger.dart';
import 'package:flutter/foundation.dart';

/// The owner index of samples the customer's server publishes (Server
/// API); no participant has it.
const int serverIndex = 65535;

/// `DataSample.from` (and ranked users) for samples from the server.
const String serverSender = 'server';

/// One data sample.
@immutable
final class DataSample {
  /// Creates a sample.
  const DataSample({
    required this.from,
    required this.seq,
    required this.ts,
    required this.payload,
  });

  /// The publisher's user id.
  final String from;

  /// The publisher's sequence number.
  final int seq;

  /// When it was captured (server time). The time the server received it,
  /// if the sender's clock was too far off.
  final DateTime ts;

  /// The app's payload.
  final Object? payload;

  @override
  String toString() => 'DataSample($from #$seq $payload)';
}

/// One place in a `topN` aggregate.
typedef RankedValue = ({String user, num value});

/// Publishes one topic. Get one from `room.data.publish`.
final class DataPublisher {
  DataPublisher._(this._data, this.topic, this._topicId);

  final RoomData _data;

  /// The topic.
  final String topic;
  int _topicId;
  int _seq = 0;
  bool _closed = false;

  /// The DataChannel, when the topic publishes over one.
  DataChannelOut? _channel;

  /// Whether samples currently go over a DataChannel (else the WebSocket).
  bool get overChannel => _channel?.isOpen ?? false;

  /// Send one sample. The payload is usually a map of numbers and strings;
  /// it must fit the topic's `max_bytes` once CBOR-encoded. Samples over
  /// the topic's input rate are dropped by the server.
  Future<void> send(Object? payload) async {
    if (_closed) throw StateError('DataPublisher($topic) is closed');
    final frame = Cbor.encode([
      0,
      _topicId,
      ++_seq,
      _data._port.clock.nowMs(),
      payload,
    ]);
    final channel = _channel;
    if (channel != null && channel.isOpen) {
      channel.send(frame);
      return;
    }
    await _data._request(wire.MessageTypes.dataSend, {
      'topic': topic,
      'samples': [base64.encode(frame)],
    });
  }

  /// Stop publishing; the server drops your latest value.
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    _data._publishers.remove(topic);
    await _channel?.close();
    _channel = null;
    await _data._request(wire.MessageTypes.dataClose, {'topic': topic});
  }
}

final class _Topic {
  _Topic(this.name);

  final String name;
  final controller = StreamController<DataSample>.broadcast();
  final latest = ValueNotifier<Map<String, DataSample>>(const {});
  final aggregates = ValueNotifier<Map<String, Object?>>(const {});
  final history = DataHistory();
  int listeners = 0;
  bool subscribed = false;

  /// The DataChannel it arrives on, if any.
  DataChannelIn? channel;
}

/// Data tracks: publish topics, receive samples.
final class RoomData {
  /// Created by `LiveRoom`.
  RoomData(this._port);

  final RoomPort _port;
  final _topics = <String, _Topic>{};
  final _publishers = <String, DataPublisher>{};

  /// Declared topics, from the join result.
  Map<String, wire.DataTopicDecl> _declared = const {};

  _Topic _topic(String name) => _topics.putIfAbsent(name, () => _Topic(name));

  Future<Object> _request(String type, Map<String, Object?> d) {
    final signal = _port.signal ?? (throw const NotConnectedException());
    return signal.request<Object>(type, d);
  }

  /// Start publishing [topic] (needs `publish:data:<topic>`). `latest`
  /// topics go over a DataChannel when one opens, else the WebSocket.
  Future<DataPublisher> publish(String topic) async {
    final existing = _publishers[topic];
    if (existing != null) return existing;
    final p = DataPublisher._(this, topic, _topicIdOf(topic) ?? 0);
    await _open(p);
    return _publishers[topic] = p;
  }

  /// A topic's id: its index among the declared topics, by name.
  int? _topicIdOf(String topic) {
    final names = _declared.keys.toList()..sort();
    final i = names.indexOf(topic);
    return i < 0 ? null : i;
  }

  Future<void> _open(DataPublisher p) async {
    final media = _port.media;
    final latest = _declared[p.topic]?.delivery == wire.DataDelivery.latest;
    if (media != null && latest && _topicIdOf(p.topic) != null) {
      try {
        p._channel = await media.publishData(p.topic);
        return;
      } on Object catch (e) {
        Log.w('data channel for ${p.topic} failed; using the WebSocket', e);
      }
    }
    final res =
        await _request(wire.MessageTypes.dataOpen, {'topic': p.topic})
            as wire.DataOpenResult;
    p._topicId = res.topicId;
  }

  /// Samples of [topic] as they arrive. Subscribes while listened to.
  Stream<DataSample> samples(String topic) {
    final t = _topic(topic);
    late final StreamController<DataSample> out;
    StreamSubscription<DataSample>? sub;
    out = StreamController<DataSample>(
      onListen: () {
        sub = t.controller.stream.listen(out.add);
        if (t.listeners++ == 0) unawaited(_subscribe(t));
      },
      onCancel: () async {
        await sub?.cancel();
        if (--t.listeners == 0) await _unsubscribe(t);
      },
    );
    return out.stream;
  }

  /// Each publisher's newest sample of [topic] (user id → sample), from
  /// the join snapshot and live batches. Subscribe with [samples] to keep
  /// it current.
  ValueListenable<Map<String, DataSample>> latest(String topic) =>
      _topic(topic).latest;

  /// For the frame of video track [trackId] now on screen: each
  /// publisher's newest sample of [topic] captured at or before it. Frames'
  /// capture times are in server time (the SFU writes the clock reports), like
  /// samples'. Exact when the publisher also sends sound; for a camera alone it
  /// can run late by about the time their upload takes. Before the first frame
  /// this is [latest]. Subscribe with [samples] to keep it current.
  Future<Map<String, DataSample>> atFrame(String topic, String trackId) async {
    final t = _topic(topic);
    final captureMs = await _port.frameCaptureMs(trackId);
    return captureMs == null ? t.latest.value : t.history.at(captureMs);
  }

  /// The topic's aggregates, by key: `max:bpm` → a
  /// number, `topN:bpm:5` → a list of [RankedValue], best first. Updated
  /// while subscribed with [samples].
  ValueListenable<Map<String, Object?>> aggregates(String topic) =>
      _topic(topic).aggregates;

  Future<void> _subscribe(_Topic t) async {
    final media = _port.media;
    if (media != null && _topicIdOf(t.name) != null) {
      try {
        t
          ..channel = await media.subscribeData(
            t.name,
            (bytes) => _onBytes(t.name, bytes, live: true),
          )
          ..subscribed = true;
        return;
      } on Object catch (e) {
        Log.w('data channel for ${t.name} failed; using the WebSocket', e);
      }
    }
    try {
      await _request(wire.MessageTypes.dataSubscribe, {'topic': t.name});
      t.subscribed = true;
    } on AllezException catch (e) {
      t.controller.addError(e);
    }
  }

  Future<void> _unsubscribe(_Topic t) async {
    if (!t.subscribed) return;
    t.subscribed = false;
    await t.channel?.close();
    t.channel = null;
    try {
      await _request(wire.MessageTypes.dataUnsubscribe, {'topic': t.name});
    } on AllezException catch (e) {
      Log.w('data.unsubscribe ${t.name} failed', e);
    }
  }

  /// A (re)join: reseed from the snapshot, then restore publishers and
  /// subscriptions on the new connection (its DataChannels are new).
  Future<void> onJoined(
    Map<String, String>? snapshot,
    Map<String, wire.DataTopicDecl>? declared,
  ) async {
    _declared = declared ?? const {};
    if (snapshot != null) {
      for (final t in _topics.values) {
        t.latest.value = const {};
      }
      for (final MapEntry(key: name, value: frame) in snapshot.entries) {
        _onFrame(name, frame, live: false);
      }
    }
    for (final p in _publishers.values) {
      p._channel = null;
      try {
        await _open(p);
      } on AllezException catch (e) {
        Log.w('reopening data topic ${p.topic} failed', e);
      }
    }
    for (final t in _topics.values.where((t) => t.listeners > 0)) {
      t.channel = null;
      await _subscribe(t);
    }
  }

  /// `data.batch` arrived.
  void onBatch(wire.DataBatchEvent e) => _onFrame(e.topic, e.frame, live: true);

  /// A participant left: their latest values go.
  void onLeft(String userId) {
    for (final t in _topics.values) {
      t.history.remove(userId);
      if (t.latest.value.containsKey(userId)) {
        t.latest.value = {...t.latest.value}..remove(userId);
      }
    }
  }

  void _onFrame(String name, String frame, {required bool live}) {
    final Uint8List bytes;
    try {
      bytes = base64.decode(frame);
    } on FormatException catch (e) {
      Log.w('bad data batch on $name', e);
      return;
    }
    _onBytes(name, bytes, live: live);
  }

  void _onBytes(String name, Uint8List bytes, {required bool live}) {
    final List<Object?> rows;
    try {
      final v = Cbor.decode(bytes);
      if (v is List && v.length == 5 && v[1] == 'agg' && v[4] is Map) {
        _onAggregates(name, v[4]! as Map<Object?, Object?>);
        return;
      }
      if (v is! List || v.length != 5 || v[1] != 'batch' || v[4] is! List) {
        throw const FormatException('not a batch');
      }
      rows = v[4]! as List<Object?>;
    } on FormatException catch (e) {
      Log.w('bad data batch on $name', e);
      return;
    }
    final byIndex = {
      for (final p in _port.state.value.participants.values) p.index: p.id,
      serverIndex: serverSender,
    };
    final t = _topic(name);
    final latest = {...t.latest.value};
    for (final row in rows) {
      if (row is! List || row.length != 4) continue;
      final [owner, seq, ts, payload] = row;
      if (owner is! int || seq is! int || ts is! int) continue;
      final from = byIndex[owner];
      if (from == null) continue;
      final s = DataSample(
        from: from,
        seq: seq,
        ts: DateTime.fromMillisecondsSinceEpoch(ts),
        payload: _plain(payload),
      );
      latest[from] = s;
      t.history.add(s);
      if (live && !t.controller.isClosed) t.controller.add(s);
    }
    t.latest.value = latest;
  }

  void _onAggregates(String name, Map<Object?, Object?> values) {
    final byIndex = {
      for (final p in _port.state.value.participants.values) p.index: p.id,
      serverIndex: serverSender,
    };
    _topic(name).aggregates.value = {
      for (final MapEntry(:key, :value) in values.entries)
        if (key is String)
          key: value is List
              ? <RankedValue>[
                  for (final e in value)
                    if (e case [
                      final int owner,
                      final num v,
                    ] when byIndex[owner] != null)
                      (user: byIndex[owner]!, value: v),
                ]
              : value,
    };
  }

  /// CBOR maps decode with `Object?` keys; string-keyed maps become
  /// `Map<String, Object?>` for apps.
  static Object? _plain(Object? v) => switch (v) {
    final Uint8List b => b,
    final Map<Object?, Object?> m when m.keys.every((k) => k is String) => {
      for (final MapEntry(:key, :value) in m.entries)
        key! as String: _plain(value),
    },
    final List<Object?> l => [for (final e in l) _plain(e)],
    _ => v,
  };

  /// Release everything.
  void dispose() {
    for (final t in _topics.values) {
      unawaited(t.channel?.close());
      unawaited(t.controller.close());
      t.latest.dispose();
      t.aggregates.dispose();
    }
  }
}
