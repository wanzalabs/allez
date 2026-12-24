import "server-only";

import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { apiFromSignalling, config } from "./config";
import { apiToken, ConsoleError, joinToken } from "./console";
import { PROJECT_COOKIE, readSession, SESSION_COOKIE } from "./session";
import { hostToken } from "./token";

/** What someone signed in may ask of the Allez server, whichever way they signed in. */
export interface Host {
  /** A token to join `room` as its host, and where. */
  join(room: string, name: string): Promise<{ url: string; token: string }>;
  /** Call the server's HTTP API. Stream keys travel in bodies only, never in logs or URLs. */
  api(path: string, init?: RequestInit): Promise<Response>;
}

/**
 * Who is asking, or the response to send when nobody is signed in. Every
 * route handler starts here (the proxy checks too).
 */
export async function requireHost(): Promise<Host | NextResponse> {
  const c = config();
  const session = await readSession((await cookies()).get(c.mode === "console" ? PROJECT_COOKIE : SESSION_COOKIE)?.value, c.sessionSecret);
  if (c.mode === "password" && session?.kind === "admin") {
    return {
      join: async (room, name) => ({ url: c.serverUrl, token: await hostToken(c.tokenSecret, { hostId: c.hostId, name, room }) }),
      api: (path, init) => send(`${c.apiUrl}${path}`, c.apiSecret, init),
    };
  }
  if (c.mode === "console" && session?.kind === "console") {
    return {
      join: (room, name) => joinToken(c, session.access, room, name),
      // Asked for each time, so that whoever loses their role can do nothing more.
      api: async (path, init) => {
        const { url, token } = await apiToken(c, session.access);
        return send(`${c.apiUrl ?? apiFromSignalling(url)}${path}`, token, init);
      },
    };
  }
  return signedOut();
}

const signedOut = () => NextResponse.json({ error: "sign in first" }, { status: 401 });

function send(url: string, bearer: string | undefined, init: RequestInit = {}): Promise<Response> {
  const headers = new Headers(init.headers);
  if (bearer) headers.set("authorization", `Bearer ${bearer}`);
  if (init.body) headers.set("content-type", "application/json");
  return fetch(url, { ...init, headers, cache: "no-store" });
}

/** What to answer when a console refused, or couldn't be reached. */
export const refusal = (e: unknown) => (e instanceof ConsoleError && e.status === 401 ? signedOut() : NextResponse.json({ error: { code: "unavailable", message: e instanceof ConsoleError ? e.message : "the Allez server can't be reached" } }, { status: 502 }));

/** Pass the server's answer on (status and JSON), or why there's none. */
export async function relay(res: Promise<Response>): Promise<Response> {
  try {
    const r = await res;
    const body = await r.text();
    return new Response(body || null, { status: r.status, headers: { "content-type": "application/json", "cache-control": "no-store" } });
  } catch (e) {
    return refusal(e);
  }
}
