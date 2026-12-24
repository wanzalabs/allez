import { type NextRequest, NextResponse } from "next/server";

import { config as studio } from "./lib/config";
import { projectPath, splitProject } from "./lib/paths";
import { connectCookie, isHttps, PROJECT_COOKIE, readSession, SESSION_COOKIE } from "./lib/session";

/** How long signing in at the console may take. */
const CONNECT_SECONDS = 600;

const random = (bytes: number) => Buffer.from(crypto.getRandomValues(new Uint8Array(bytes))).toString("base64url");

/** Everything needs a session, except signing in itself. */
export async function proxy(request: NextRequest) {
  const c = studio();
  const session = await readSession(request.cookies.get(c.mode === "console" ? PROJECT_COOKIE : SESSION_COOKIE)?.value, c.sessionSecret);
  const path = request.nextUrl.pathname;
  const signedOut = () => NextResponse.json({ error: "sign in first" }, { status: 401 });

  if (c.mode === "password") {
    if (path === "/login" || path === "/api/login") return NextResponse.next();
    if (session?.kind === "admin" && !splitProject(path)) return NextResponse.next();
    return path.startsWith("/api/") ? signedOut() : NextResponse.redirect(new URL(session ? "/" : "/login", request.url));
  }

  if (path === "/connect") return NextResponse.next();
  const at = splitProject(path);
  // There's no choosing a project here: the console has the list.
  if (!at) return path.startsWith("/api/") ? signedOut() : NextResponse.redirect(c.consoleUrl);
  const api = at.rest.startsWith("/api/");
  if (session?.kind === "console" && session.project.id === at.project) {
    // One set of API routes; the session says which project they're for.
    return api ? NextResponse.rewrite(new URL(`${at.rest}${request.nextUrl.search}`, request.url)) : NextResponse.next();
  }
  if (api) return signedOut();
  // Off to the console, which comes back to /connect. The state is what
  // tells our own visitor from one someone else sent there with their code.
  const state = random(24);
  // PKCE: the code is worth nothing without this, which never leaves the
  // cookie until we show it to the console ourselves.
  const verifier = random(32);
  const challenge = Buffer.from(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier))).toString("base64url");
  const to = new URL("/studio/authorize", c.consoleUrl);
  to.search = new URLSearchParams({ project: at.project, state, challenge }).toString();
  const res = NextResponse.redirect(to);
  res.cookies.set(connectCookie(state), `${at.project}.${verifier}`, { httpOnly: true, sameSite: "lax", secure: isHttps(request), path: "/connect", maxAge: CONNECT_SECONDS });
  res.headers.set("cache-control", "no-store");
  return res;
}

export const config = {
  matcher: ["/((?!_next/static|_next/image|favicon.ico).*)"],
};
