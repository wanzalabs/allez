import { NextResponse } from "next/server";

import { fileSize } from "@/lib/file-size";
import { badRoom, EGRESS_ID } from "@/lib/guard";
import { requireHost } from "@/lib/host";

const FILE = /^[A-Za-z0-9_-][A-Za-z0-9_.-]{0,127}\.(mp4|webm|json|jsonl)$/;

/** Download a recording's file (streamed through; the server's API secret stays here). HEAD says whether it's ready. */
async function file(req: Request, { params }: { params: Promise<{ room: string; id: string; name: string }> }) {
  const { room, id, name } = await params;
  const host = await requireHost();
  if (host instanceof Response) return host;
  const refused = badRoom(room);
  if (refused) return refused;
  if (!EGRESS_ID.test(id) || !FILE.test(name)) return NextResponse.json({ error: "not found" }, { status: 404 });
  const path = `/v0/rooms/${room}/egress/${id}/files/${name}`;
  // HEAD says "ready" and the size in its own header: a Content-Length on a
  // bodiless response kept Next's server waiting for the body.
  if (req.method === "HEAD") {
    const { status, size } = await fileSize(() => host.api(path, { method: "HEAD", redirect: "manual" }));
    return new Response(null, { status, headers: { "cache-control": "no-store", ...(size === undefined ? {} : { "x-file-size": String(size) }) } });
  }
  const r = await host.api(path).catch(() => undefined);
  if (!r || !r.ok) return new Response(null, { status: r?.status === 404 ? 404 : 502 });
  const len = r.headers.get("content-length");
  const headers = new Headers({ "content-type": r.headers.get("content-type") ?? "application/octet-stream", "cache-control": "no-store", "content-disposition": `attachment; filename="${room}-${name}"` });
  if (len) headers.set("content-length", len);
  return new Response(r.body, { status: 200, headers });
}

export const GET = file;
export const HEAD = file;
