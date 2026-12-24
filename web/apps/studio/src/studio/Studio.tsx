"use client";

import { RoomProvider, useConnect } from "@allezrtc/react";
import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react";

import { base, storageKey } from "@/lib/paths";
import { ToastProvider } from "@/ui/Toasts";

import { PreJoin } from "./PreJoin";
import { StudioScreen } from "./StudioScreen";
import { Summary } from "./Summary";
import type { Settings, Summary as Result, Workspace } from "./types";
import { type LocalMedia, useLocalMedia } from "./useLocalMedia";

const SETTINGS_KEY = () => storageKey("settings");
const DEFAULTS: Settings = { name: "Host", room: "", orientation: "portrait", cameraId: "", micId: "", speakerId: "" };

async function fetchToken(room: string, name: string): Promise<{ url: string; token: string }> {
  const res = await fetch(`${base()}/api/token`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ room, name }) });
  if (res.status === 401) location.assign(base() || "/login");
  if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? `token: HTTP ${res.status}`);
  return res.json() as Promise<{ url: string; token: string }>;
}

const noop = () => () => undefined;

/** Studio needs the browser (devices, media, storage): it renders on the client only. */
export function Studio({ workspace }: { workspace?: Workspace }) {
  const client = useSyncExternalStore(noop, () => true, () => false);
  return client ? <StudioApp workspace={workspace} /> : <div className="summary muted">Loading…</div>;
}

/** Setup, then the green room and live screen, then the summary. */
function StudioApp({ workspace }: { workspace: Workspace | undefined }) {
  const [phase, setPhase] = useState<"setup" | "room" | "ended">("setup");
  const [settings, setSettings] = useState<Settings>({ ...DEFAULTS, name: workspace?.userName ?? DEFAULTS.name });
  const [result, setResult] = useState<Result>();
  const media = useLocalMedia(settings);

  useEffect(() => {
    try {
      const kept = localStorage.getItem(SETTINGS_KEY());
      if (kept) setSettings((s) => ({ ...s, ...(JSON.parse(kept) as Partial<Settings>) }));
    } catch {
      // Defaults.
    }
  }, []);
  const change = useCallback((next: Partial<Settings>) => {
    setSettings((s) => {
      const merged = { ...s, ...next };
      localStorage.setItem(SETTINGS_KEY(), JSON.stringify(merged));
      return merged;
    });
  }, []);
  const done = useCallback((r: Result) => {
    setResult(r);
    setPhase("ended");
  }, []);

  if (phase === "setup") return <PreJoin workspace={workspace} settings={settings} change={change} media={media} enter={() => setPhase("room")} />;
  if (phase === "ended" && result) return <Summary result={result} again={() => setPhase("setup")} />;
  return <Session workspace={workspace} settings={settings} change={change} media={media} done={done} />;
}

/** Fetch where to connect, then join and show the live screen. */
function Session({ workspace, settings, change, media, done }: { workspace: Workspace | undefined; settings: Settings; change: (next: Partial<Settings>) => void; media: LocalMedia; done: (r: Result) => void }) {
  const [url, setUrl] = useState<string>();
  const [error, setError] = useState<string>();
  useEffect(() => {
    fetchToken(settings.room, settings.name).then((r) => setUrl(r.url), (e: unknown) => setError(String(e)));
  }, [settings.room, settings.name]);
  // The token function fetches a fresh token for every join and renewal.
  const options = useMemo(() => (url ? { url, token: () => fetchToken(settings.room, settings.name).then((r) => r.token), deviceId: "studio" } : undefined), [url, settings.room, settings.name]);
  const { room, error: joinError } = useConnect(options, `${url}/${settings.room}`);
  const problem = error ?? joinError?.message;
  if (problem)
    return (
      <div className="summary">
        <div className="card">
          <p className="error">Couldn't join: {problem}</p>
          <button className="btn" onClick={() => done({ room: settings.room, startedAt: undefined, endedAt: Date.now(), peakViewers: 0, messages: 0, recordings: [], recording: false, ended: "lost" })}>Back</button>
        </div>
      </div>
    );
  if (!room) return <div className="summary muted">Connecting…</div>;
  return (
    <RoomProvider room={room}>
      <ToastProvider>
        <StudioScreen workspace={workspace} settings={settings} change={change} media={media} done={done} />
      </ToastProvider>
    </RoomProvider>
  );
}
