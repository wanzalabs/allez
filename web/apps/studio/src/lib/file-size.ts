/**
 * Whether a recording's file can be downloaded, and its size. `head` asks the
 * Allez server without following redirects: a file in storage redirects to
 * a signed link, which storage accepts for GET only, so that one is asked for
 * its first byte. Every body is read to its end: Next keeps a copy of a
 * response, and cancelling one of the two never finishes.
 */
export async function fileSize(head: () => Promise<Response>): Promise<{ status: 200 | 404 | 502; size?: number }> {
  try {
    const r = await head();
    if (r.ok) return { status: 200, size: Number(r.headers.get("content-length")) || 0 };
    const link = r.headers.get("location");
    if (r.status !== 302 || !link) return { status: r.status === 404 ? 404 : 502 };
    // A plain fetch: the API secret isn't for storage.
    const stored = await fetch(link, { headers: { range: "bytes=0-0" }, cache: "no-store" });
    if (stored.status !== 206) return { status: 502 };
    await stored.arrayBuffer();
    return { status: 200, size: Number(stored.headers.get("content-range")?.split("/")[1]) || 0 };
  } catch {
    return { status: 502 };
  }
}
