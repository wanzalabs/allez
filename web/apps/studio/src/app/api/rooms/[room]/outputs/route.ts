import { NextResponse } from "next/server";

import { outputRequest } from "@/lib/egress";
import { badRoom } from "@/lib/guard";
import { relay, requireHost } from "@/lib/host";

/** The room's outputs (recordings, restreams) while it's live. */
export async function GET(_req: Request, { params }: { params: Promise<{ room: string }> }) {
  const { room } = await params;
  const host = await requireHost();
  if (host instanceof Response) return host;
  const refused = badRoom(room);
  if (refused) return refused;
  return relay(host.api(`/v0/rooms/${room}/egress`));
}

/**
 * Start an output: `{kind: "record", orientation, only?}` records the room as
 * one video, or just the person `only` names; `{kind: "rtmp", url, orientation}` restreams to YouTube, Twitch or
 * any RTMP ingest (the URL carries the stream key). Both carry the composed
 * scene, following the layout bar, in the live's format.
 */
export async function POST(req: Request, { params }: { params: Promise<{ room: string }> }) {
  const { room } = await params;
  const host = await requireHost();
  if (host instanceof Response) return host;
  const refused = badRoom(room);
  if (refused) return refused;
  const asked = outputRequest((await req.json().catch(() => ({}))) as Record<string, unknown>);
  if ("error" in asked) return NextResponse.json({ error: { code: "bad_request", message: asked.error } }, { status: 400 });
  return relay(host.api(`/v0/rooms/${room}/egress`, { method: "POST", body: JSON.stringify(asked) }));
}
