import type { ChatMessage, Invite, Snapshot, StateEntry, RoomCounts } from "../protocol/generated/index.js";
import type { ServerEvent } from "../signal.js";
import { Chat } from "./chat.js";
import { Cohost, type InviteClosed } from "./cohost.js";
import { Moderation } from "./moderation.js";
import type { RoomPort } from "./port.js";
import { SharedState } from "./shared-state.js";

/** Who is talking (only published microphones count). */
export interface Speakers {
  /** Who has the floor; it only changes to someone else, so it stays set through pauses. */
  dominant?: string;
  /** Everyone speaking right now. */
  speaking: ReadonlySet<string>;
}

/** What the features tell the room's listeners. */
export type FeatureEvents = {
  chat: readonly ChatMessage[];
  sharedState: { key: string; entry: StateEntry | undefined };
  invites: ReadonlyMap<string, Invite>;
  inviteClosed: InviteClosed;
  speakers: Speakers;
  counts: RoomCounts;
};

/** A room's collaboration features, kept from the snapshot and the events. */
export class RoomFeatures {
  readonly chat: Chat;
  readonly state: SharedState;
  readonly cohost: Cohost;
  readonly moderation: Moderation;
  speakers: Speakers = { speaking: new Set() };
  counts: RoomCounts | undefined;

  constructor(port: RoomPort, private readonly emit: <K extends keyof FeatureEvents>(type: K, payload: FeatureEvents[K]) => void) {
    this.chat = new Chat(port, (m) => emit("chat", m));
    this.state = new SharedState(port, (key, entry) => emit("sharedState", { key, entry }));
    this.cohost = new Cohost(port, (i) => emit("invites", i), (c) => emit("inviteClosed", c));
    this.moderation = new Moderation(port);
  }

  /** A fresh join (not a resume). */
  reset(snapshot: Snapshot): void {
    this.chat.reset(snapshot);
    this.state.reset(snapshot);
    this.cohost.reset(snapshot);
    this.speakers = { speaking: new Set() };
    this.emit("speakers", this.speakers);
    if (snapshot.counts) {
      this.counts = snapshot.counts;
      this.emit("counts", snapshot.counts);
    }
  }

  onEvent(event: ServerEvent): void {
    this.chat.onEvent(event);
    this.state.onEvent(event);
    this.cohost.onEvent(event);
    if (event.type === "room.speakers") {
      this.speakers = { ...(event.payload.dominant ? { dominant: event.payload.dominant } : {}), speaking: new Set(event.payload.speaking) };
      this.emit("speakers", this.speakers);
    } else if (event.type === "room.counts") {
      this.counts = event.payload;
      this.emit("counts", event.payload);
    }
  }
}
