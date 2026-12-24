import type { ChatMessage, ConnectionState, DataSample, Invite, LocalTrack, Participant, RemoteTrack, RoomCounts, SelfInfo, Speakers, StateEntry, Track } from "@allezrtc/client";

import { useEffect, useState } from "react";

import { useRoom } from "./context.js";
import { useEmitterValue } from "./store.js";

/** Where the connection is. */
export function useConnectionState(): ConnectionState {
  return useEmitterValue(useRoom(), ["state"], (r) => r.state);
}

/** You, as the room sees you (role, capabilities). */
export function useSelf(): SelfInfo | undefined {
  return useEmitterValue(useRoom(), ["joined", "role.changed"], (r) => r.self && { ...r.self });
}

/** Everyone in the room, yourself included. */
export function useParticipants(): Participant[] {
  return useEmitterValue(useRoom(), ["participants"], (r) => [...r.participants.values()]);
}

/** One participant, if present. */
export function useParticipant(userId: string): Participant | undefined {
  return useEmitterValue(useRoom(), ["participants"], (r) => r.participants.get(userId), [userId]);
}

/** Every published track in the room. */
export function useTracks(): Track[] {
  return useEmitterValue(useRoom(), ["tracks"], (r) => [...r.tracks.values()]);
}

/** What you publish. */
export function useLocalTracks(): LocalTrack[] {
  return useEmitterValue(useRoom(), ["localTracks"], (r) => [...r.localTracks]);
}

/** What you receive. */
export function useRemoteTracks(): RemoteTrack[] {
  return useEmitterValue(useRoom(), ["remoteTracks"], (r) => [...r.remoteTracks]);
}

/** Who is talking. */
export function useSpeakers(): Speakers {
  return useEmitterValue(useRoom(), ["speakers"], (r) => r.speakers);
}

/** Whether `userId` is talking now. */
export function useIsSpeaking(userId: string): boolean {
  return useEmitterValue(useRoom(), ["speakers"], (r) => r.speakers.speaking.has(userId), [userId]);
}

/** Viewer and co-host counts. */
export function useCounts(): RoomCounts | undefined {
  return useEmitterValue(useRoom(), ["counts"], (r) => r.counts);
}

/** Chat messages, oldest first, and the chat API (`send`, `delete`, `loadOlder`…). */
export function useChat(): { messages: readonly ChatMessage[]; chat: ReturnType<typeof useRoom>["chat"] } {
  const room = useRoom();
  const messages = useEmitterValue(room, ["chat"], (r) => r.chat.messages);
  return { messages, chat: room.chat };
}

/** A shared state key: its entry (value, revision, writer) and the state API. */
export function useSharedState(key: string): { entry: StateEntry | undefined; state: ReturnType<typeof useRoom>["sharedState"] } {
  const room = useRoom();
  const entry = useEmitterValue(room, ["sharedState", "joined"], (r) => r.sharedState.get(key), [key]);
  return { entry, state: room.sharedState };
}

/** Pending co-host invitations you can see. */
export function useInvites(): Invite[] {
  return useEmitterValue(useRoom(), ["invites"], (r) => [...r.cohost.invites.values()]);
}

/** Each sender's latest sample on a data topic (subscribe to the topic to keep it live). */
export function useDataLatest(topic: string): ReadonlyMap<string, DataSample> {
  const room = useRoom();
  return useEmitterValue(room.data, ["latest"], (d) => new Map(d.latest(topic)), [topic]);
}

/**
 * Each sender's sample that belongs to the frame of video `track` now on
 * screen, for data drawn over a video (`room.data.atFrame`). Checked every
 * `everyMs`; subscribe to the topic to keep it live.
 */
export function useDataAtFrame(topic: string, track: string | undefined, everyMs = 100): ReadonlyMap<string, DataSample> {
  const { data } = useRoom();
  const [picked, setPicked] = useState<ReadonlyMap<string, DataSample>>(() => new Map());
  useEffect(() => {
    if (track === undefined) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const check = async () => {
      const next = await data.atFrame(topic, track);
      if (stopped) return;
      // Render only when a sample changed.
      setPicked((was) => (was.size === next.size && [...next].every(([user, s]) => was.get(user) === s) ? was : next));
      timer = setTimeout(() => void check(), everyMs);
    };
    void check();
    return () => {
      stopped = true;
      clearTimeout(timer);
      setPicked(new Map());
    };
  }, [data, topic, track, everyMs]);
  return picked;
}

/** The server's aggregates on a data topic (sums, rankings). */
export function useDataAggregates(topic: string): Record<string, unknown> {
  const room = useRoom();
  return useEmitterValue(room.data, ["aggregates"], (d) => d.aggregates(topic), [topic]);
}
