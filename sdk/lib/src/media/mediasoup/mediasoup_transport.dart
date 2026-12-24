part of 'mediasoup_engine.dart';

// Transports with ICE servers. The client library's
// `create…TransportFromMap` passes an empty ICE server list, so TURN relays
// from `transport.create` would be dropped; these build the same transports
// through the typed calls, passing the relays (and relay-only ICE when
// asked).

extension _Transports on MediasoupEngine {
  ms.Transport _newTransport(String direction, wire.TransportCreateResult r) {
    final iceServers = [
      for (final s in r.iceServers)
        RTCIceServer(
          urls: s.urls,
          username: s.username ?? '',
          credential: s.credential,
          credentialType: RTCIceCredentialType.password,
        ),
    ];
    final iceParameters = ms.IceParameters.fromMap(r.iceParameters);
    final iceCandidates = [
      for (final c in r.iceCandidates) ms.IceCandidate.fromMap(c),
    ];
    final dtlsParameters = ms.DtlsParameters.fromMap(r.dtlsParameters);
    final sctpParameters = switch (r.sctpParameters) {
      final sctp? => ms.SctpParameters.fromMap(sctp),
      null => null,
    };
    final policy = _forceRelay ? RTCIceTransportPolicy.relay : null;
    // What the library's `…FromMap` passes besides the ICE servers. Not
    // `const`: the library writes into these maps.
    final constraints = <String, dynamic>{
      'optional': [
        {'googDscp': true},
      ],
    };
    final settings = <String, dynamic>{'encodedInsertableStreams': false};
    return direction == 'send'
        ? _device.createSendTransport(
            id: r.transportId,
            iceParameters: iceParameters,
            iceCandidates: iceCandidates,
            dtlsParameters: dtlsParameters,
            sctpParameters: sctpParameters,
            iceServers: iceServers,
            iceTransportPolicy: policy,
            proprietaryConstraints: constraints,
            additionalSettings: settings,
            producerCallback: _onProducer,
            dataProducerCallback: _onDataProducer,
          )
        : _device.createRecvTransport(
            id: r.transportId,
            iceParameters: iceParameters,
            iceCandidates: iceCandidates,
            dtlsParameters: dtlsParameters,
            sctpParameters: sctpParameters,
            iceServers: iceServers,
            iceTransportPolicy: policy,
            proprietaryConstraints: constraints,
            additionalSettings: settings,
            consumerCallback: _onConsumer,
            dataConsumerCallback: _onDataConsumer,
          );
  }
}
