/**
 * A console's projects each have their own part of the site, `/p/<project>`:
 * pages, API and cookie. Two projects open in two tabs can't mix.
 */
export const projectPath = (id: string) => `/p/${id}`;
const PROJECT = /^\/p\/([A-Za-z0-9_-]{1,64})(\/.*)?$/;

/** The project in a path, and what's below it. */
export function splitProject(path: string): { project: string; rest: string } | undefined {
  const m = PROJECT.exec(path);
  return m ? { project: m[1]!, rest: m[2] ?? "/" } : undefined;
}

/** In the browser: what the Studio's own addresses start with ("" for one that isn't a console's). */
export function base(): string {
  const at = typeof location === "undefined" ? undefined : splitProject(location.pathname);
  return at ? projectPath(at.project) : "";
}

/** In the browser: where something is kept. A project's destinations must never start with another's live. */
export const storageKey = (name: string) => `allez-studio${base().replace("/p/", ":")}:${name}`;
