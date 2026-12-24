import { jwtVerify, SignJWT } from "jose";

/** The admin's session. */
export const SESSION_COOKIE = "studio_session";
/**
 * A console's: one per project, each under that project's path. A name of
 * its own, as a browser may still have an admin's cookie from this address.
 */
export const PROJECT_COOKIE = "studio_project_session";
/** Remembers which project someone went to sign in for. One per attempt, so that two tabs can sign in at once. */
export const connectCookie = (state: string) => `studio_connect_${state}`;
/** How long a login lasts. */
export const SESSION_HOURS = 12;

export interface Project {
  id: string;
  name: string;
  environment: "development" | "production";
}
/** Who is signed in: the admin of this Studio, or someone a console let into one project. */
export type Session =
  | { kind: "admin" }
  | {
      kind: "console";
      project: Project;
      userName: string;
      /** What the console knows this session by. Worth nothing without the Studio's own secret. */
      access: string;
    };

/** A signed session. */
export function signSession(secret: Uint8Array, session: Session = { kind: "admin" }, now = Date.now(), seconds = SESSION_HOURS * 3600): Promise<string> {
  return new SignJWT({ ...session })
    .setProtectedHeader({ alg: "HS256" })
    .setIssuedAt(Math.floor(now / 1000))
    .setExpirationTime(Math.floor(now / 1000) + seconds)
    .setAudience("allez-studio")
    .sign(secret);
}

/** The session in `token`, if it's valid and unexpired. */
export async function readSession(token: string | undefined, secret: Uint8Array): Promise<Session | undefined> {
  if (!token) return undefined;
  try {
    const { payload } = await jwtVerify(token, secret, { audience: "allez-studio", algorithms: ["HS256"] });
    return payload.kind === "admin" || payload.kind === "console" ? (payload as unknown as Session) : undefined;
  } catch {
    return undefined;
  }
}

/** Whether cookies set in answer to this request can be `Secure`: a proxy in front may have ended the TLS. */
export const isHttps = (request: Request) => new URL(request.url).protocol === "https:" || request.headers.get("x-forwarded-proto") === "https";

/** Compare without leaking where they differ. */
export function sameSecret(a: string, b: string): boolean {
  const x = new TextEncoder().encode(a);
  const y = new TextEncoder().encode(b);
  let diff = x.length ^ y.length;
  for (let i = 0; i < Math.max(x.length, y.length); i++) diff |= (x[i] ?? 0) ^ (y[i] ?? 0);
  return diff === 0;
}
