import { type NextRequest, NextResponse } from "next/server";

import { config } from "@/lib/config";
import { ConsoleError, exchange } from "@/lib/console";
import { projectPath } from "@/lib/paths";
import { connectCookie, isHttps, PROJECT_COOKIE, signSession } from "@/lib/session";

/** Back from the console with a one-time code: swap it for a session in that project. */
export async function GET(request: NextRequest) {
  const c = config();
  if (c.mode !== "console") return new Response(null, { status: 404 });
  const code = request.nextUrl.searchParams.get("code") ?? "";
  const state = request.nextUrl.searchParams.get("state") ?? "";
  const cookie = /^[A-Za-z0-9_-]{32}$/.test(state) ? connectCookie(state) : undefined;
  const [project, verifier] = (cookie && request.cookies.get(cookie)?.value.split(".")) || [];
  // Not a sign-in this browser began, or one that took too long.
  if (!cookie || !project || !verifier || !code) return problem("This link has expired.", c.consoleUrl, 400);
  let res: NextResponse;
  try {
    const got = await exchange(c, code, verifier);
    if (got.project.id !== project) return problem("This link is for another project.", c.consoleUrl, 400);
    const path = projectPath(project);
    res = NextResponse.redirect(new URL(path, request.url));
    // Lax, not strict: the browser comes here from the console's site, and
    // would leave a strict cookie out of the page that follows.
    const session = await signSession(c.sessionSecret, { kind: "console", project: got.project, userName: got.user.name, access: got.access }, Date.now(), got.expires_in);
    res.cookies.set(PROJECT_COOKIE, session, { httpOnly: true, sameSite: "lax", secure: isHttps(request), path, maxAge: got.expires_in });
  } catch (e) {
    return e instanceof ConsoleError && e.status !== 502 ? problem("This link has expired.", c.consoleUrl, 400) : problem("The console can't be reached. Try again in a moment.", c.consoleUrl, 502);
  }
  res.cookies.set(cookie, "", { path: "/connect", maxAge: 0 });
  res.headers.set("cache-control", "no-store");
  return res;
}

/** A plain page: there's no session to show the Studio with. `text` is ours, never the visitor's. */
const problem = (text: string, consoleUrl: string, status: number) =>
  new Response(
    `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Allez Studio</title><body style="margin:0;min-height:100vh;display:grid;place-items:center;background:#000;color:#fff;font:15px/1.5 system-ui,sans-serif"><main style="padding:24px;text-align:center"><h1 style="font-size:20px">${text}</h1><p style="color:#a3a3a3">Open the Studio from your project in the console.</p><p><a style="color:#fff" href="${consoleUrl}">Go to the console</a></p></main></body></html>`,
    { status, headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", "referrer-policy": "no-referrer" } },
  );
