import { NextResponse } from "next/server";

import { refusal, requireHost } from "@/lib/host";
import { ROOM_ID } from "@/lib/room-id";

/** A host token for a room (whoever is signed in goes live as its host). */
export async function POST(request: Request) {
  const host = await requireHost();
  if (host instanceof Response) return host;
  const body = (await request.json().catch(() => ({}))) as { room?: unknown; name?: unknown };
  const room = typeof body.room === "string" ? body.room.trim() : "";
  const name = typeof body.name === "string" && body.name.trim() ? body.name.trim().slice(0, 64) : "Host";
  if (!ROOM_ID.test(room)) return NextResponse.json({ error: "room ids are letters, digits, '.', '_' and '-' (up to 64)" }, { status: 400 });
  try {
    const { url, token } = await host.join(room, name);
    return NextResponse.json({ url, token }, { headers: { "cache-control": "no-store" } });
  } catch (e) {
    return refusal(e);
  }
}
