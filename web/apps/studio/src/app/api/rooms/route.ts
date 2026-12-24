import { relay, requireHost } from "@/lib/host";

/** The rooms that are live now, the newest first. */
export async function GET() {
  const host = await requireHost();
  if (host instanceof Response) return host;
  return relay(host.api("/v0/rooms?limit=50"));
}
