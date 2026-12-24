// The two things a backend does with Allez: make tokens, and call the
// Server API. There is no SDK to install for either.
import { createHmac } from "node:crypto";

const API = process.env.ALLEZ_API_URL ?? "http://127.0.0.1:7880";

export type Role = "host" | "audience";

/**
 * Signs a JWT with the server's token secret (HS256). On a server with several
 * projects, the key's id in the header says which project's secret it is.
 */
function sign(claims: Record<string, unknown>, seconds: number): string {
  const secret = process.env.ALLEZ_TOKEN_SECRET;
  if (!secret) throw new Error("ALLEZ_TOKEN_SECRET is not set");
  const kid = process.env.ALLEZ_TOKEN_KEY_ID;
  const now = Math.floor(Date.now() / 1000);
  const encode = (value: unknown) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const body = `${encode({ alg: "HS256", typ: "JWT", ...(kid && { kid }) })}.${encode({ iss: "live-class", iat: now, exp: now + seconds, ...claims })}`;
  return `${body}.${createHmac("sha256", secret).update(body).digest("base64url")}`;
}

/** What a member may do. Video and audio work only while they are on camera. */
const MEMBER = ["subscribe", "chat:send", "publish:video", "publish:audio", "publish:data:reps"];

/** What the coach may do. */
const COACH = [
  "subscribe",
  "chat:send",
  "chat:moderate",
  "publish:video",
  "publish:audio",
  "publish:data:count",
  "invite",
  "moderate",
  "room:end",
];

/** Lets one person into one room. */
export function joinToken(user: { id: string; name: string }, room: string, role: Role): string {
  return sign({ sub: user.id, name: user.name, room, role, caps: role === "host" ? COACH : MEMBER }, 3600);
}

/** The rules of a class. */
const POLICY = {
  // Members go on camera and back to watching as they like.
  cohost_mode: "open",
  max_cohosts: 24,
  data_tracks: {
    // The coach counts out loud and taps; members see the number on the
    // video frame it belongs to.
    count: {
      schema: {
        type: "object",
        properties: {
          set: { type: "integer", minimum: 1, maximum: 20 },
          rep: { type: "integer", minimum: 0, maximum: 200 },
        },
        required: ["set", "rep"],
      },
      delivery: "latest",
      rate_in_hz: 10,
      fanout: "all",
    },
    // What each member has done in the current set.
    reps: {
      schema: {
        type: "object",
        properties: {
          set: { type: "integer", minimum: 1, maximum: 20 },
          reps: { type: "integer", minimum: 0, maximum: 200 },
        },
        required: ["set", "reps"],
      },
      delivery: "latest",
      rate_in_hz: 10,
      rate_out_hz: 4,
      fanout: "all",
    },
  },
};

async function api(method: string, path: string, body?: unknown): Promise<Response> {
  return fetch(API + path, {
    method,
    headers: {
      authorization: `Bearer ${sign({ sub: "live-class", room: "*", role: "host" }, 60)}`,
      "content-type": "application/json",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(5000),
  });
}

export async function createRoom(room: string): Promise<void> {
  const answer = await api("POST", "/v0/rooms", { room_id: room, policy: POLICY });
  // 409: it is live already.
  if (!answer.ok && answer.status !== 409) {
    throw new Error(`creating ${room} failed: ${answer.status} ${await answer.text()}`);
  }
}

/** When the room started and how many people are in it; null if not live. */
export async function getRoom(room: string): Promise<{ startedAt: number; people: number } | null> {
  const answer = await api("GET", `/v0/rooms/${encodeURIComponent(room)}`);
  if (answer.status === 404) return null;
  if (!answer.ok) throw new Error(`reading ${room} failed: ${answer.status}`);
  const { room: info, counts } = (await answer.json()) as {
    room: { started_at: number };
    counts: { viewers: number; cohosts: number };
  };
  return { startedAt: info.started_at, people: counts.viewers + counts.cohosts };
}
