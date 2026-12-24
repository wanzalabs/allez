import { storageKey } from "@/lib/paths";

/** Where a live can be restreamed (RTMP ingests). */
export type Platform = "youtube" | "twitch" | "facebook" | "custom";

export const PLATFORMS: Record<Platform, { label: string; server: string; keyHelp: string }> = {
  youtube: { label: "YouTube Live", server: "rtmp://a.rtmp.youtube.com/live2", keyHelp: "YouTube Studio → Go live → Stream key" },
  twitch: { label: "Twitch", server: "rtmp://live.twitch.tv/app", keyHelp: "Twitch Creator Dashboard → Settings → Stream → Primary stream key" },
  facebook: { label: "Facebook Live", server: "rtmps://live-api-s.facebook.com:443/rtmp", keyHelp: "Facebook Live Producer → Streaming software → Stream key" },
  custom: { label: "Custom RTMP", server: "", keyHelp: "The stream key your service gave you (leave empty if it's in the URL)" },
};

/** A saved destination. The stream key is kept for this browser session only. */
export interface Destination {
  id: string;
  name: string;
  platform: Platform;
  server: string;
  enabled: boolean;
}

const LIST = () => storageKey("destinations");
const KEYS = () => storageKey("destination-keys");

export function loadDestinations(): Destination[] {
  try {
    return JSON.parse(localStorage.getItem(LIST()) ?? "[]") as Destination[];
  } catch {
    return [];
  }
}

export function saveDestinations(list: Destination[]): void {
  localStorage.setItem(LIST(), JSON.stringify(list));
}

/** Stream keys: sessionStorage (gone when the tab closes), never localStorage. */
export function keyOf(id: string): string | undefined {
  try {
    return (JSON.parse(sessionStorage.getItem(KEYS()) ?? "{}") as Record<string, string>)[id];
  } catch {
    return undefined;
  }
}

export function setKey(id: string, key: string | undefined): void {
  const all = JSON.parse(sessionStorage.getItem(KEYS()) ?? "{}") as Record<string, string>;
  if (key) all[id] = key;
  else delete all[id];
  sessionStorage.setItem(KEYS(), JSON.stringify(all));
}

/** The ingest URL: server + "/" + key (RTMP convention). */
export function ingestUrl(d: Destination): string | undefined {
  const key = keyOf(d.id);
  if (!d.server) return undefined;
  if (!key) return d.platform === "custom" ? d.server : undefined;
  return `${d.server.replace(/\/+$/, "")}/${key}`;
}
