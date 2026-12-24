import { cookies } from "next/headers";
import { redirect } from "next/navigation";

import { config } from "@/lib/config";
import { PROJECT_COOKIE, readSession } from "@/lib/session";
import { Studio } from "@/studio/Studio";

/** The Studio in a console's project. The proxy has checked that the session is for it. */
export default async function ProjectStudio({ params }: { params: Promise<{ project: string }> }) {
  const c = config();
  const session = await readSession((await cookies()).get(PROJECT_COOKIE)?.value, c.sessionSecret);
  if (c.mode !== "console" || session?.kind !== "console" || session.project.id !== (await params).project) redirect("/");
  return <Studio workspace={{ project: session.project, userName: session.userName, consoleUrl: `${c.consoleUrl}/projects/${session.project.id}/studio` }} />;
}
