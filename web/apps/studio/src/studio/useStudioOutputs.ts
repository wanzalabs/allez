"use client";

import type { Egress, Room } from "@allezrtc/client";
import { useCallback, useEffect, useRef, useState } from "react";

import { othersRecordings } from "@/lib/egress";

import { type Destination, ingestUrl, loadDestinations, saveDestinations, setKey } from "./destinationStore";
import { outputsStarted, rememberOutput } from "./outputStore";
import type { Orientation, Recording, RecordScope } from "./types";
import { running, useOutputs } from "./useOutputs";

/** Who is on air: `live` anyone, `onAir` this Studio, `others` another host. `host` is whom "Host only" records. */
interface OnAir {
  live: boolean;
  onAir: boolean;
  others: boolean;
  host: string | undefined;
}

/** Recording and restreaming for the studio: which output is whose, and starting them with the live. */
export function useStudioOutputs(room: Room, roomId: string, orientation: Orientation, { live, onAir, others, host }: OnAir, report: (e: string) => void) {
  const { outputs, start, stop } = useOutputs(room, roomId);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [byDestination, setByDestination] = useState<Record<string, string>>(() => outputsStarted(roomId));
  /** Destinations being started. */
  const [busy, setBusy] = useState<string[]>([]);
  const [recordings, setRecordings] = useState<Recording[]>([]);
  const recordingId = recordings.at(-1)?.id;
  /** Recordings already shown, or whose failure was told. */
  const known = useRef(new Set<string>());
  const wasOnAir = useRef(false);
  useEffect(() => setDestinations(loadDestinations()), []);
  const find = (id: string | undefined) => (id ? outputs.find((o) => o.egress_id === id) : undefined);

  const update = useCallback((next: Destination[]) => {
    setDestinations(next);
    saveDestinations(next);
  }, []);

  const send = useCallback(
    async (d: Destination) => {
      const url = ingestUrl(d);
      if (!url) return report(`${d.name}: add the stream key first`);
      setBusy((b) => [...b, d.id]);
      try {
        const e = await start({ kind: "rtmp", url, orientation });
        rememberOutput(roomId, d.id, e.egress_id);
        setByDestination((m) => ({ ...m, [d.id]: e.egress_id }));
      } catch (e) {
        report(`${d.name}: ${e instanceof Error ? e.message : String(e)}`);
      } finally {
        setBusy((b) => b.filter((id) => id !== d.id));
      }
    },
    [start, report, orientation, roomId],
  );

  // Going live starts every switched-on destination. Joining a live that
  // another host is on doesn't: what it's sent to is already decided.
  useEffect(() => {
    if (onAir && !wasOnAir.current && !others) for (const d of destinations) if (d.enabled) void send(d);
    wasOnAir.current = onAir;
  }, [onAir, others, destinations, send]);

  // The room records itself, or did before a reload: show that one too.
  useEffect(() => {
    const { running: found, failed } = othersRecordings(outputs, known.current);
    for (const o of [...found, ...failed]) known.current.add(o.egress_id);
    for (const o of failed) report(`Recording: ${o.error ?? "it failed"}`);
    const recorded = room.room?.policy.recording;
    const scope: RecordScope = recorded?.auto && recorded.who === "hosts" ? "host" : "everyone";
    if (found.length > 0) setRecordings((all) => [...all, ...found.filter((o) => !all.some((r) => r.id === o.egress_id)).map((o) => ({ id: o.egress_id, scope }))]);
  }, [outputs, room, report]);

  const toggle = useCallback(
    (d: Destination) => {
      // In a live the switch says what is being sent; before it, what will be.
      const current = find(byDestination[d.id]);
      const enabled = live ? !running(current) : !d.enabled;
      update(destinations.map((x) => (x.id === d.id ? { ...x, enabled } : x)));
      if (!live) return;
      if (enabled) void send(d);
      else void stop(current!.egress_id).catch((e: unknown) => report(String(e)));
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [destinations, live, byDestination, outputs, send, stop, update, report],
  );

  const add = useCallback(
    (d: Destination, key: string) => {
      setKey(d.id, key || undefined);
      update([...destinations, d]);
      if (live) void send(d);
    },
    [destinations, live, send, update],
  );

  const remove = useCallback(
    (d: Destination) => {
      setKey(d.id, undefined);
      update(destinations.filter((x) => x.id !== d.id));
    },
    [destinations, update],
  );

  const record = useCallback(async (scope: RecordScope) => {
    try {
      if (scope === "host" && !host) throw new Error("no host is on air");
      const { egress_id: id } = await start({ kind: "record", orientation, ...(scope === "host" ? { only: host! } : {}) });
      known.current.add(id);
      setRecordings((all) => [...all.filter((r) => r.id !== id), { id, scope }]);
    } catch (e) {
      report(`Recording: ${e instanceof Error ? e.message : String(e)}`);
    }
  }, [host, start, orientation, report]);

  const stopRecording = useCallback(async () => {
    if (recordingId) await stop(recordingId).catch((e: unknown) => report(String(e)));
  }, [recordingId, stop, report]);

  const stopOutput = useCallback((id: string) => void stop(id).catch((e: unknown) => report(String(e))), [stop, report]);
  // Restreams this Studio didn't start. One it is just starting isn't known by its id yet.
  const mine = new Set(Object.values(byDestination));
  const elsewhere = busy.length > 0 ? [] : outputs.filter((o) => o.type === "rtmp" && running(o) && !mine.has(o.egress_id));

  return {
    destinations,
    busy,
    elsewhere,
    stopOutput,
    outputOf: (d: Destination): Egress | undefined => find(byDestination[d.id]),
    toggle,
    add,
    remove,
    recording: find(recordingId),
    recordings,
    record,
    stopRecording,
  };
}
