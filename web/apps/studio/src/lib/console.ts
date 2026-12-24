import type { ConsoleConfig } from "./config";
import type { Project } from "./session";

/**
 * A console's side of the Studio: people sign in there and it
 * decides what they may do. Every call carries the secret the two share.
 */
const TIMEOUT_MS = 10_000;

/** The console said no: `status` is its answer (401 for access that ended). */
export class ConsoleError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

async function call<T>(c: ConsoleConfig, path: string, body: object): Promise<T> {
  const res = await fetch(`${c.consoleUrl}/api/studio/${path}`, {
    method: "POST",
    headers: { authorization: `Bearer ${c.consoleSecret}`, "content-type": "application/json" },
    body: JSON.stringify(body),
    cache: "no-store",
    // Nothing of ours follows a redirect elsewhere.
    redirect: "error",
    signal: AbortSignal.timeout(TIMEOUT_MS),
  }).catch(() => undefined);
  if (!res) throw new ConsoleError(502, "the console can't be reached");
  const answer = (await res.json().catch(() => ({}))) as T & { error?: string };
  if (!res.ok) throw new ConsoleError(res.status === 401 || res.status === 400 ? res.status : 502, answer.error ?? `the console answered ${res.status}`);
  return answer;
}

/** Swap the one-time code for access to the project it was made for. */
export const exchange = (c: ConsoleConfig, code: string, verifier: string) => call<{ access: string; expires_in: number; project: Project; user: { name: string } }>(c, "session", { code, verifier });
/** A host's token for a room, and where to connect. */
export const joinToken = (c: ConsoleConfig, access: string, room: string, name: string) => call<{ url: string; token: string }>(c, "token", { access, for: "room", room, name });
/** A token for the server's API, good for a minute, and the server's address. */
export const apiToken = (c: ConsoleConfig, access: string) => call<{ url: string; token: string }>(c, "token", { access, for: "api" });
/** Signing out: the console forgets the access. */
export const endAccess = (c: ConsoleConfig, access: string) => call<object>(c, "end", { access });
