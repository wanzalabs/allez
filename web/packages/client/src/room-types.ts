import type { FeatureEvents } from "./features/features.js";
import type { LocalTrack } from "./media/local-track.js";
import type { RemoteTrack } from "./media/remote-track.js";
import type { DeviceFactory } from "./media/session.js";
import type { Participant, RoomJoinResult, ServerEvents, Track } from "./protocol/generated/index.js";
import type { ReconnectOptions } from "./reconnect.js";
import type { WebSocketConstructor } from "./signal.js";

/** A join token, or a function that fetches a fresh one (from your backend). A function is needed for renewals and reconnects after expiry. */
export type TokenSource = string | (() => Promise<string>);

/** How a `Room` connects. */
export interface RoomOptions {
  /** The server's signalling URL, such as `wss://rtc.example.com/v0/ws`. */
  url: string;
  /** The join token your backend minted. */
  token: TokenSource;
  /** This browser's id (one session per device); generated and kept in `localStorage` by default. */
  deviceId?: string;
  /** A request's time limit (default 10 s). */
  requestTimeoutMs?: number;
  /** How often to ping (default 5 s); pings keep the connection and the server clock. */
  pingIntervalMs?: number;
  /** A ping without a pong for this long means the connection is lost (default 5 s). */
  pingTimeoutMs?: number;
  /** How reconnecting is paced. */
  reconnect?: ReconnectOptions;
  /** For tests and non-browser runtimes. */
  WebSocket?: WebSocketConstructor;
  /** Use DataChannels for data topics where WebRTC is available (default on; off: always the WebSocket). */
  dataChannels?: boolean;
  /** Receive everyone's audio and video as it's published (default on; off: call `subscribe`). */
  autoSubscribe?: boolean;
  /** For tests: makes the mediasoup device (with a fake handler). */
  mediaDevice?: DeviceFactory;
}

/** Where the connection is. */
export type ConnectionState = "idle" | "connecting" | "connected" | "reconnecting" | "disconnected";

/** Why a room connection ended for good. */
export type EndReason = "left" | "kicked" | "ended" | "replaced" | "expired" | "refused" | "lost";

/** A room's own events, plus every server event by its message type. */
export type RoomEvents = {
  [K in keyof ServerEvents]: ServerEvents[K];
} & {
  /** Joined, the first time or again after a reconnect (`resumed`: the session carried on). */
  joined: RoomJoinResult;
  /** The connection state changed. */
  state: ConnectionState;
  /** The people in the room changed. */
  participants: ReadonlyMap<string, Participant>;
  /** The published tracks changed. */
  tracks: ReadonlyMap<string, Track>;
  /** You now receive a track (auto-subscribed, or by `subscribe`). */
  track: RemoteTrack;
  /** What you publish changed. */
  localTracks: readonly LocalTrack[];
  /** What you receive changed. */
  remoteTracks: readonly RemoteTrack[];
  /** The connection ended for good. */
  disconnected: { reason: EndReason; closeCode?: number; message?: string };
} & FeatureEvents;
