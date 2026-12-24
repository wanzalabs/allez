import { NextResponse } from "next/server";

import { config } from "@/lib/config";
import { isHttps, sameSecret, SESSION_COOKIE, SESSION_HOURS, signSession } from "@/lib/session";

/** Sign in with the admin password. */
export async function POST(request: Request) {
  const c = config();
  // With a console, people sign in there.
  if (c.mode !== "password") return new Response(null, { status: 404 });
  const body = (await request.json().catch(() => ({}))) as { password?: unknown };
  if (typeof body.password !== "string" || !sameSecret(body.password, c.password)) {
    // Slow down guessing a little.
    await new Promise((r) => setTimeout(r, 500));
    return NextResponse.json({ error: "wrong password" }, { status: 401 });
  }
  const res = NextResponse.json({ ok: true });
  res.cookies.set(SESSION_COOKIE, await signSession(c.sessionSecret), {
    httpOnly: true,
    sameSite: "strict",
    secure: isHttps(request),
    path: "/",
    maxAge: SESSION_HOURS * 3600,
  });
  return res;
}
