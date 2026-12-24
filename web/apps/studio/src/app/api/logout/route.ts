import { cookies } from "next/headers";
import { NextResponse } from "next/server";

import { config } from "@/lib/config";
import { endAccess } from "@/lib/console";
import { projectPath } from "@/lib/paths";
import { PROJECT_COOKIE, readSession, SESSION_COOKIE } from "@/lib/session";

export async function POST() {
  const c = config();
  const name = c.mode === "console" ? PROJECT_COOKIE : SESSION_COOKIE;
  const session = await readSession((await cookies()).get(name)?.value, c.sessionSecret);
  const res = NextResponse.json({ ok: true });
  const project = session?.kind === "console" ? session.project.id : undefined;
  // If the console can't be told, the access ends by itself within hours.
  if (c.mode === "console" && session?.kind === "console") await endAccess(c, session.access).catch(() => undefined);
  res.cookies.set(name, "", { path: project ? projectPath(project) : "/", maxAge: 0 });
  return res;
}
