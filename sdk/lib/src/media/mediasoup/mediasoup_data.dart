part of 'mediasoup_engine.dart';

// DataChannels on the mediasoup transports.
//
// Client-library limit: `produceData` takes an int `maxRetransmits`, where
// 0 means "never resend" and anything else forces the channel unordered,
// so it can't open an ordered, reliable channel. Publishing therefore
// uses DataChannels for `latest` topics only (unordered, no resends);
// `every` / `event` topics publish over the WebSocket. Receiving takes the
// server's stream parameters as they are, so every delivery works.

extension _DataChannels on MediasoupEngine {
  void _listenProduceData(ms.Transport transport) {
    transport.on('producedata', (Map<dynamic, dynamic> d) async {
      final callback = d['callback'] as Function;
      final errback = d['errback'] as Function;
      try {
        final params = d['sctpStreamParameters'] as ms.SctpStreamParameters;
        final reply = await _signal.request<wire.DataOpenResult>(
          wire.MessageTypes.dataOpen,
          {
            'topic': d['label'] as String,
            'transport_id': transport.id,
            'sctp_stream_parameters': _streamParams(params),
          },
        );
        Function.apply(callback, [reply.trackId]);
      } on Object catch (e) {
        Function.apply(errback, [e]);
      }
    });
  }

  Future<DataChannelOut> _publishData(String topic) async {
    final transport = await _sendTransport();
    final waiter = Completer<ms.DataProducer>();
    _dataProducerWaiters[topic] = waiter;
    transport.produceData(
      ordered: false,
      maxRetransmits: 0,
      label: topic,
    );
    final producer = await waiter.future.timeout(const Duration(seconds: 10));
    return _MsDataOut(producer);
  }

  Future<DataChannelIn> _subscribeData(
    String topic,
    void Function(Uint8List message) onMessage,
  ) async {
    final transport = await _recvTransport();
    final reply = await _signal.request<wire.DataSubscribeResult>(
      wire.MessageTypes.dataSubscribe,
      {'topic': topic, 'transport_id': transport.id},
    );
    final (id, producerId, params) = (
      reply.consumerId,
      reply.dataProducerId,
      reply.sctpStreamParameters,
    );
    if (id == null || producerId == null || params == null) {
      throw const MediaNegotiationException('server sent no data consumer');
    }
    final waiter = Completer<ms.DataConsumer>();
    _dataConsumerWaiters[id] = waiter;
    transport.consumeData(
      id: id,
      dataProducerId: producerId,
      sctpStreamParameters: ms.SctpStreamParameters(
        streamId: (params['streamId'] as num).toInt(),
        ordered: params['ordered'] as bool?,
        maxPacketLifeTime: (params['maxPacketLifeTime'] as num?)?.toInt(),
        maxRetransmits: (params['maxRetransmits'] as num?)?.toInt(),
      ),
      label: topic,
    );
    final consumer = await waiter.future.timeout(const Duration(seconds: 10));
    consumer.on('message', (Map<dynamic, dynamic> m) {
      final message = m['data'];
      if (message is RTCDataChannelMessage && message.isBinary) {
        onMessage(message.binary);
      }
    });
    return _MsDataIn(consumer);
  }

  void _onDataProducer(ms.DataProducer producer) => _dataProducerWaiters
      .remove(producer.dataChannel.label ?? '')
      ?.complete(producer);

  void _onDataConsumer(ms.DataConsumer consumer, [Object? accept]) =>
      _dataConsumerWaiters.remove(consumer.id)?.complete(consumer);
}

/// The stream parameters mediasoup takes. The client library's `toMap`
/// writes nulls and keys (`priority`, `label`) the server rejects, and
/// `maxPacketLifeTime: 0` next to `maxRetransmits`, which mediasoup
/// refuses ("cannot provide both"): a zero lifetime means "not set".
Map<String, Object> _streamParams(ms.SctpStreamParameters p) => {
  'streamId': p.streamId,
  if (p.ordered case final ordered?) 'ordered': ordered,
  if (p.maxPacketLifeTime case final life? when life > 0)
    'maxPacketLifeTime': life
  else if (p.maxRetransmits case final retransmits?)
    'maxRetransmits': retransmits,
};

final class _MsDataOut implements DataChannelOut {
  _MsDataOut(this._producer);

  final ms.DataProducer _producer;

  @override
  bool get isOpen =>
      !_producer.closed &&
      _producer.readyState == RTCDataChannelState.RTCDataChannelOpen;

  @override
  void send(Uint8List message) => _producer.send(message);

  @override
  Future<void> close() async => _producer.close();
}

final class _MsDataIn implements DataChannelIn {
  _MsDataIn(this._consumer);

  final ms.DataConsumer _consumer;

  @override
  Future<void> close() async => _consumer.close();
}
