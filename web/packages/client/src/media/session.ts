import { Device } from "mediasoup-client";
import type { types as ms } from "mediasoup-client";

import { AllezError } from "../errors.js";
import type { Layer, MediaProduceRequest, Orientation, TransportCreateResult } from "../protocol/generated/index.js";
import type { SignalClient } from "../signal.js";
import { FrameTime } from "./frame-time.js";

/** What a published track carries, for the server. */
export interface ProduceInfo {
  source: MediaProduceRequest["source"];
  paused?: boolean;
  orientation?: Orientation;
  layers?: Layer[];
}

/** Makes the mediasoup device (tests pass one with a fake handler). */
export type DeviceFactory = () => Device;

/** Camera simulcast layers: a quarter, half and full size. */
export const CAMERA_LAYERS: readonly ms.RtpEncodingParameters[] = [
  { rid: "r0", scaleResolutionDownBy: 4, maxBitrate: 150_000, maxFramerate: 15, scalabilityMode: "L1T3" },
  { rid: "r1", scaleResolutionDownBy: 2, maxBitrate: 500_000, maxFramerate: 30, scalabilityMode: "L1T3" },
  { rid: "r2", scaleResolutionDownBy: 1, maxBitrate: 2_000_000, maxFramerate: 30, scalabilityMode: "L1T3" },
];

function transportOptions(reply: TransportCreateResult): ms.TransportOptions {
  return {
    id: reply.transport_id,
    iceParameters: reply.ice_parameters as unknown as ms.IceParameters,
    iceCandidates: reply.ice_candidates as unknown as ms.IceCandidate[],
    dtlsParameters: reply.dtls_parameters as unknown as ms.DtlsParameters,
    sctpParameters: reply.sctp_parameters as unknown as ms.SctpParameters | undefined,
    iceServers: reply.ice_servers.map((s) => ({ urls: s.urls, ...(s.username ? { username: s.username } : {}), ...(s.credential ? { credential: s.credential } : {}) })),
  };
}

/** The stream parameters mediasoup takes: no nulls, and a lifetime or a retransmit count, not both. */
function streamParams(p: ms.SctpStreamParameters): Record<string, unknown> {
  return {
    streamId: p.streamId,
    ...(p.ordered === undefined ? {} : { ordered: p.ordered }),
    ...(p.maxPacketLifeTime ? { maxPacketLifeTime: p.maxPacketLifeTime } : p.maxRetransmits === undefined ? {} : { maxRetransmits: p.maxRetransmits }),
  };
}

/**
 * Media on one connection: the mediasoup device and the send transport.
 * A reconnect gets a new session (the server's transports went with the
 * old connection).
 */
export class MediaSession {
  private deviceInstance: Device | undefined;
  private send: Promise<ms.Transport> | undefined;
  private recv: Promise<ms.Transport> | undefined;
  private readonly producers = new Map<string, ms.Producer>();
  private readonly consumers = new Map<string, ms.Consumer>();
  private readonly frameTimes = new WeakMap<ms.Consumer, FrameTime>();
  private readonly dataChannels = new Set<ms.DataProducer | ms.DataConsumer>();
  private started: Promise<void> | undefined;
  /** Chrome's simulcast offer has no RTCP CNAME, which mediasoup refuses: one per session. */
  private readonly cname = `web-${crypto.randomUUID().slice(0, 8)}`;

  constructor(
    private readonly signal: SignalClient,
    private readonly deviceFactory: DeviceFactory = () => new Device(),
  ) {}

  /** Made on first use: a room that never sends media never needs WebRTC. */
  private get device(): Device {
    this.deviceInstance ??= this.deviceFactory();
    return this.deviceInstance;
  }

  /** Load the router's capabilities and tell the server ours (once). */
  start(): Promise<void> {
    this.started ??= (async () => {
      const caps = await this.signal.request("media.capabilities", {});
      await this.device.load({ routerRtpCapabilities: caps.router_rtp_capabilities as unknown as ms.RtpCapabilities });
      // SCTP capabilities are optional, and the server doesn't use them.
      await this.signal.request("media.device", { rtp_capabilities: this.device.rtpCapabilities as unknown as Record<string, unknown> });
    })();
    return this.started;
  }

  private async transport(direction: "send" | "recv"): Promise<ms.Transport> {
    await this.start();
    const reply = await this.signal.request("transport.create", { direction, sctp: true });
    const options = transportOptions(reply);
    const transport = direction === "send" ? this.device.createSendTransport(options) : this.device.createRecvTransport(options);
    transport.on("connect", ({ dtlsParameters }, callback, errback) => {
      this.signal
        .request("transport.connect", { transport_id: transport.id, dtls_parameters: dtlsParameters as unknown as Record<string, unknown> })
        .then(() => callback(), errback);
    });
    return transport;
  }

  private recvTransport(): Promise<ms.Transport> {
    this.recv ??= this.transport("recv");
    return this.recv;
  }

  /** Receive `trackId`: the consumer id and the browser track. */
  async consume(trackId: string): Promise<{ consumerId: string; track: MediaStreamTrack; paused: boolean }> {
    const transport = await this.recvTransport();
    const reply = await this.signal.request("media.subscribe", { track_id: trackId, transport_id: transport.id });
    const consumer = await transport.consume({
      id: reply.consumer_id,
      producerId: trackId,
      kind: reply.kind,
      rtpParameters: reply.rtp_parameters as unknown as ms.RtpParameters,
    });
    this.consumers.set(consumer.id, consumer);
    // The server creates consumers paused until the client is ready.
    await this.signal.request("media.consumer_resume", { consumer_id: consumer.id });
    return { consumerId: consumer.id, track: consumer.track, paused: reply.paused };
  }

  /** Stop receiving. */
  async unconsume(consumerId: string): Promise<void> {
    this.consumers.get(consumerId)?.close();
    this.consumers.delete(consumerId);
    if (!this.signal.closed) await this.signal.request("media.unsubscribe", { consumer_id: consumerId });
  }

  private sendTransport(): Promise<ms.Transport> {
    this.send ??= (async () => {
      const transport = await this.transport("send");
      transport.on("produce", ({ kind, rtpParameters, appData }, callback, errback) => {
        const info = appData as unknown as ProduceInfo;
        rtpParameters.rtcp = { ...rtpParameters.rtcp, cname: rtpParameters.rtcp?.cname || this.cname };
        this.signal
          .request("media.produce", {
            transport_id: transport.id,
            kind,
            source: info.source,
            rtp_parameters: rtpParameters as unknown as Record<string, unknown>,
            ...(info.paused ? { paused: true } : {}),
            ...(info.orientation ? { orientation: info.orientation } : {}),
            ...(info.layers ? { layers: info.layers } : {}),
          })
          .then((r) => callback({ id: r.track_id }), errback);
      });
      transport.on("producedata", ({ sctpStreamParameters, label }, callback, errback) => {
        this.signal
          .request("data.open", { topic: label ?? "", transport_id: transport.id, sctp_stream_parameters: streamParams(sctpStreamParameters) })
          .then((r) => callback({ id: r.track_id }), errback);
      });
      return transport;
    })();
    return this.send;
  }

  /** Publish `track`; resolves with the server's track id. */
  async produce(track: MediaStreamTrack, info: ProduceInfo, encodings?: ms.RtpEncodingParameters[]): Promise<string> {
    const transport = await this.sendTransport();
    if (!this.device.canProduce(track.kind as ms.MediaKind)) throw new AllezError(`this browser can't send ${track.kind} to this server`);
    const producer = await transport.produce({
      track,
      stopTracks: false,
      ...(encodings ? { encodings: [...encodings] } : {}),
      ...(track.kind === "audio" ? { codecOptions: { opusDtx: true, opusFec: true } } : {}),
      appData: info as unknown as ms.AppData,
    });
    if (info.paused) producer.pause();
    this.producers.set(producer.id, producer);
    return producer.id;
  }

  /** Send `topic` over an unordered, never-resent DataChannel (for `latest` topics). */
  async openData(topic: string): Promise<{ send(bytes: Uint8Array): void; readonly open: boolean; close(): void }> {
    const transport = await this.sendTransport();
    const producer = await transport.produceData({ ordered: false, maxRetransmits: 0, label: topic });
    this.dataChannels.add(producer);
    return {
      send: (bytes) => producer.send(bytes as unknown as ArrayBuffer),
      get open() {
        return !producer.closed && producer.readyState === "open";
      },
      close: () => {
        producer.close();
        this.dataChannels.delete(producer);
      },
    };
  }

  /** Receive `topic` over a DataChannel; the server picks its delivery. */
  async subscribeData(topic: string, onMessage: (bytes: Uint8Array) => void): Promise<{ close(): void }> {
    const transport = await this.recvTransport();
    const reply = await this.signal.request("data.subscribe", { topic, transport_id: transport.id });
    if (!reply.consumer_id || !reply.data_producer_id || !reply.sctp_stream_parameters) throw new AllezError("the server sent no data consumer");
    const consumer = await transport.consumeData({
      id: reply.consumer_id,
      dataProducerId: reply.data_producer_id,
      sctpStreamParameters: reply.sctp_stream_parameters as unknown as ms.SctpStreamParameters,
      label: topic,
    });
    this.dataChannels.add(consumer);
    consumer.on("message", (data: unknown) => {
      if (data instanceof ArrayBuffer) onMessage(new Uint8Array(data));
      else if (ArrayBuffer.isView(data)) onMessage(new Uint8Array(data.buffer, data.byteOffset, data.byteLength));
    });
    return {
      close: () => {
        consumer.close();
        this.dataChannels.delete(consumer);
      },
    };
  }

  /** Stop sending `trackId`. */
  close(trackId: string): void {
    this.producers.get(trackId)?.close();
    this.producers.delete(trackId);
  }

  /** Pause or resume sending (the server is told separately). */
  setPaused(trackId: string, paused: boolean): void {
    const p = this.producers.get(trackId);
    if (!p) return;
    if (paused) p.pause();
    else p.resume();
  }

  /** Send a different track on the same producer (a device switch). */
  async replace(trackId: string, track: MediaStreamTrack): Promise<void> {
    await this.producers.get(trackId)?.replaceTrack({ track });
  }

  /** The browser's stats for what `trackId` sends (undefined if not sent on this connection). */
  async producerStats(trackId: string): Promise<RTCStatsReport | undefined> {
    return this.producers.get(trackId)?.getStats();
  }

  /** When the frame on screen from `consumerId` was captured (server clock; undefined before the first). */
  async frameTime(consumerId: string, now: () => number): Promise<number | undefined> {
    const consumer = this.consumers.get(consumerId);
    if (!consumer) return undefined;
    let time = this.frameTimes.get(consumer);
    if (!time) this.frameTimes.set(consumer, (time = new FrameTime()));
    return time.read((await consumer.getStats()) as unknown as Parameters<FrameTime["read"]>[0], now());
  }

  /** The server's `media.send_layers`: send simulcast layers up to `index`. */
  async setMaxLayer(trackId: string, index: number): Promise<void> {
    const p = this.producers.get(trackId);
    if (!p || p.rtpParameters.encodings === undefined || p.rtpParameters.encodings.length < 2) return;
    await p.setMaxSpatialLayer(index);
  }

  /** Everything on this connection is gone. */
  dispose(): void {
    for (const p of this.producers.values()) p.close();
    this.producers.clear();
    for (const c of this.consumers.values()) c.close();
    this.consumers.clear();
    for (const d of this.dataChannels) d.close();
    this.dataChannels.clear();
    void this.send?.then((t) => t.close(), () => undefined);
    void this.recv?.then((t) => t.close(), () => undefined);
  }
}
