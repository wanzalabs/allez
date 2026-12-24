import { NextResponse } from "next/server";

import { badRoom, EGRESS_ID } from "@/lib/guard";
import { relay, requireHost } from "@/lib/host";

/** Stop an output (a recording is then saved; a restream ends). */
export async function DELETE(_req: Request, { params }: { params: Promise<{ room: string; id: string }> }) {
  const { room, id } = await params;
  const host = await requireHost();
  if (host instanceof Response) return host;
  const refused = badRoom(room);
  if (refused) return refused;
  if (!EGRESS_ID.test(id)) return NextResponse.json({ error: { code: "bad_request", message: "bad output id" } }, { status: 400 });
  return relay(host.api(`/v0/rooms/${room}/egress/${id}`, { method: "DELETE" }));
}
