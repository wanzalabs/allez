"use client";

import type { RoomListResponse } from "@allezrtc/client";
import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";

import { base } from "@/lib/paths";
import { ROOM_ID } from "@/lib/room-id";

import { clock } from "./Summary";

/** Coming back to the page asks again, but not more often than this (ms). */
const FRESH = 10_000;

/**
 * The rooms that are live now, whoever started them. Asked for when the page
 * opens or is come back to, and by hand; not by a timer, since a project's
 * request log has every one.
 */
export function useLiveNow() {
  const [list, setList] = useState<RoomListResponse>();
  const [problem, setProblem] = useState<string>();
  const [loading, setLoading] = useState(false);
  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await fetch(`${base()}/api/rooms`);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      setList((await res.json()) as RoomListResponse);
      setProblem(undefined);
    } catch {
      setProblem("Couldn't load the live rooms.");
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => {
    let at = Date.now();
    void load();
    const back = () => {
      if (document.visibilityState !== "visible" || Date.now() - at < FRESH) return;
      at = Date.now();
      void load();
    };
    document.addEventListener("visibilitychange", back);
    window.addEventListener("focus", back);
    return () => {
      document.removeEventListener("visibilitychange", back);
      window.removeEventListener("focus", back);
    };
  }, [load]);
  return { list, problem, loading, load };
}

const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;

/** "Live now" on the setup screen: open one to manage it, without going on air. */
export function LiveNow({ now, open }: { now: ReturnType<typeof useLiveNow>; open: (room: string) => void }) {
  const { list, problem, loading, load } = now;
  const more = list ? list.total - list.rooms.length : 0;
  return (
    <section className="live-now" aria-label="Live now">
      <div className="section-title">
        Live now
        <button type="button" className="icon-btn sm" onClick={() => void load()} disabled={loading} aria-label="Refresh" title="Refresh">
          <RefreshCw size={14} />
        </button>
      </div>
      {problem && <p className="error">{problem}</p>}
      {!problem && list?.rooms.length === 0 && <p className="faint">No room is live.</p>}
      {!!list?.rooms.length && (
        <ul>
          {list.rooms.map((r) => {
            const usable = ROOM_ID.test(r.id);
            return (
              <li key={r.id}>
                <span className="who">
                  <b title={r.id}>{r.id}</b>
                  <span>
                    {r.tracks > 0 ? clock(Date.now() - r.started_at) : "Nobody on air yet"} · {count(r.counts.viewers, "viewer")}
                    {r.counts.cohosts > 0 && ` · ${count(r.counts.cohosts, "guest")}`}
                  </span>
                </span>
                {r.tracks > 0 && <span className="badge live">LIVE</span>}
                <button type="button" className="btn sm" onClick={() => open(r.id)} disabled={!usable} aria-label={`Manage ${r.id}`} title={usable ? "Enter without going on air" : "The Studio opens rooms named with letters, digits, '.', '_' and '-'"}>
                  Manage
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {more > 0 && <p className="faint">And {more} more: enter one by its name.</p>}
    </section>
  );
}
