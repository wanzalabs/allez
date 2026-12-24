"use client";

import type { Room } from "@allezrtc/client";
import { useEffect, useRef } from "react";

/** Running numbers for the end screen: peak viewers and chat messages seen. */
export function useSessionStats(room: Room) {
  const stats = useRef({ peakViewers: 0, messages: 0 });
  useEffect(() => {
    const viewers = () => room.counts?.viewers ?? [...room.participants.values()].filter((p) => p.role === "audience").length;
    const peak = () => {
      stats.current.peakViewers = Math.max(stats.current.peakViewers, viewers());
    };
    const offs = [room.on("participants", peak), room.on("counts", peak), room.on("chat.message", () => void stats.current.messages++)];
    return () => offs.forEach((off) => off());
  }, [room]);
  return stats;
}
