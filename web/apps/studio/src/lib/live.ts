import type { Participant, Track } from "@allezrtc/client";

/** The hosts whose camera, screen or microphone is being sent, in join order. A live is on while there's one. */
export function hostsOnAir(people: Iterable<Participant>, tracks: Iterable<Track>): Participant[] {
  const sending = new Set([...tracks].filter((t) => t.kind !== "data").map((t) => t.owner));
  return [...people].filter((p) => p.role === "host" && sending.has(p.user_id)).sort((a, b) => a.idx - b.idx);
}

/** What someone sends now. `mic` and `camera` are undefined if there's none, and false while it's muted. */
export function sendingOf(userId: string, tracks: Iterable<Track>): { mic?: boolean; camera?: boolean; screen: boolean } {
  const own = [...tracks].filter((t) => t.owner === userId);
  const on = (source: Track["source"]) => {
    const t = own.find((t) => t.source === source);
    return t && !t.paused;
  };
  const mic = on("microphone");
  const camera = on("camera");
  return { ...(mic === undefined ? {} : { mic }), ...(camera === undefined ? {} : { camera }), screen: !!on("screen") };
}
