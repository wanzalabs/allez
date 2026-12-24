import { storageKey } from "@/lib/paths";

/** Which output each destination started in a room, so a reload still knows. Ids only; for this browser session. */
const KEY = (room: string) => storageKey(`outputs:${room}`);

export function outputsStarted(room: string): Record<string, string> {
  try {
    return JSON.parse(sessionStorage.getItem(KEY(room)) ?? "{}") as Record<string, string>;
  } catch {
    return {};
  }
}

export function rememberOutput(room: string, destination: string, output: string): void {
  sessionStorage.setItem(KEY(room), JSON.stringify({ ...outputsStarted(room), [destination]: output }));
}
