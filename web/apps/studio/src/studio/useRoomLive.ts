"use client";

import { useParticipants, useRoom, useSelf, useTracks } from "@allezrtc/react";
import { useEffect, useMemo, useRef, useState } from "react";

import { hostsOnAir } from "@/lib/live";

/** A host who drops and comes back within this doesn't restart the clock (ms). */
const GAP = 30_000;

/**
 * Whether the room is live, and since when: any host's doing, not only this
 * Studio's. `onAir` is when this Studio went live, if it did.
 */
export function useRoomLive(onAir: number | undefined) {
  const room = useRoom();
  const self = useSelf();
  const people = useParticipants();
  const tracks = useTracks();
  const others = useMemo(() => hostsOnAir(people, tracks).filter((p) => p.user_id !== self?.user_id), [people, tracks, self?.user_id]);
  const live = !!onAir || others.length > 0;
  const joined = !!self;
  const [since, setSince] = useState<number>();
  // Whether we were in the room before it was live. If it was live before we
  // came, the room's own start is the closest there is.
  const waited = useRef(false);
  useEffect(() => {
    if (!joined) return;
    if (live) return setSince((s) => s ?? (waited.current ? undefined : room.room?.started_at) ?? Date.now());
    waited.current = true;
    const timer = setTimeout(() => setSince(undefined), GAP);
    return () => clearTimeout(timer);
  }, [live, joined, room]);
  return { live, since, others };
}

export type RoomLive = ReturnType<typeof useRoomLive>;
