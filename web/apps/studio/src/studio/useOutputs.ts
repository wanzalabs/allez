"use client";

import type { Egress, Room } from "@allezrtc/client";
import { useCallback, useEffect, useState } from "react";

import { base } from "@/lib/paths";

async function call<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, { ...init, headers: { "content-type": "application/json" } });
  const body = (await res.json().catch(() => ({}))) as { error?: { message?: string } | string };
  if (!res.ok) throw new Error(typeof body.error === "string" ? body.error : (body.error?.message ?? `HTTP ${res.status}`));
  return body as T;
}

/** The room's outputs, kept current from `egress.updated`; start and stop them through the Studio's API. */
export function useOutputs(room: Room, roomId: string) {
  const [outputs, setOutputs] = useState<Egress[]>([]);
  const url = `${base()}/api/rooms/${encodeURIComponent(roomId)}/outputs`;
  const refresh = useCallback(async () => {
    try {
      setOutputs(await call<Egress[]>(url));
    } catch {
      // Not live yet, or the server's API is off: nothing to show.
    }
  }, [url]);
  useEffect(() => {
    void refresh();
    return room.on("egress.updated", () => void refresh());
  }, [room, refresh]);
  const start = useCallback(
    async (body: { kind: "record"; orientation: string; only?: string } | { kind: "rtmp"; url: string; orientation: string }) => {
      const e = await call<Egress>(url, { method: "POST", body: JSON.stringify(body) });
      setOutputs((all) => [...all.filter((o) => o.egress_id !== e.egress_id), e]);
      return e;
    },
    [url],
  );
  const stop = useCallback(
    async (id: string) => {
      const e = await call<Egress>(`${url}/${id}`, { method: "DELETE" });
      setOutputs((all) => all.map((o) => (o.egress_id === id ? e : o)));
    },
    [url],
  );
  return { outputs, start, stop, refresh };
}

/** Running (or about to be). */
export const running = (e: Egress | undefined) => !!e && (e.status === "starting" || e.status === "active");
