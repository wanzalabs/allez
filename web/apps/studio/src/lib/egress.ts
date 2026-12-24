import type { Egress } from "@allezrtc/client";

/** What the Studio asks the server to record or send out. */
export type OutputRequest = { type: "composite" | "rtmp"; layout: "scene"; orientation: "portrait" | "landscape"; tracks?: string[]; rtmp_url?: string };

/**
 * The server's egress request for a Studio output, or why there's none. Both
 * kinds follow the room's scene (the Studio's layout bar) in the live's
 * format. A recording with `only` (a user id) has just that person's camera,
 * screen and microphone, and keeps following them if they reconnect.
 */
export function outputRequest(body: { kind?: unknown; orientation?: unknown; url?: unknown; only?: unknown }): OutputRequest | { error: string } {
  const orientation = body.orientation === "portrait" ? "portrait" : "landscape";
  if (body.kind === "record") {
    if (body.only === undefined) return { type: "composite", layout: "scene", orientation };
    // Never a recording of everyone when one person was asked for.
    if (typeof body.only !== "string" || !body.only) return { error: "only is the user id of the person to record" };
    return { type: "composite", layout: "scene", orientation, tracks: [body.only] };
  }
  if (body.kind === "rtmp") {
    if (typeof body.url !== "string" || !/^rtmps?:\/\/[^\s]+$/.test(body.url)) return { error: "the destination needs an rtmp:// or rtmps:// URL" };
    return { type: "rtmp", rtmp_url: body.url, layout: "scene", orientation };
  }
  return { error: "kind is record or rtmp" };
}

/**
 * Recordings this Studio didn't start: the room's own (its policy records
 * every live), or one from before the page was reloaded. They're shown, and
 * can be stopped, like its own. One that failed is news once.
 */
export function othersRecordings(outputs: Egress[], known: ReadonlySet<string>): { running: Egress[]; failed: Egress[] } {
  const others = outputs.filter((o) => o.type === "composite" && !known.has(o.egress_id));
  return { running: others.filter((o) => o.status === "starting" || o.status === "active"), failed: others.filter((o) => o.status === "failed") };
}
