import { createHash } from "node:crypto";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";

import { NextRequest } from "next/server";
import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";

import { GET as connect } from "../src/app/connect/route";
import { base, splitProject, storageKey } from "../src/lib/paths";
import { PROJECT_COOKIE, readSession, type Session, SESSION_COOKIE, signSession } from "../src/lib/session";
import { proxy } from "../src/proxy";

const SECRET = "s".repeat(32);
const secret = new TextEncoder().encode(SECRET);
const STUDIO = "http://studio.test";
const PROJECT = { id: "p_one", name: "One", environment: "production" as const };
const session = (id = PROJECT.id): Session => ({ kind: "console", project: { ...PROJECT, id }, userName: "Ann", access: "acc" });

/** A console: knows one good code, and what it was asked. */
let server: Server;
let consoleUrl = "";
let asked: { path?: string; auth?: string; body: string }[] = [];
let answer: { status: number; body: object } = { status: 200, body: {} };

beforeAll(async () => {
  server = createServer(async (req, res) => {
    let body = "";
    for await (const part of req) body += part;
    asked.push({ path: req.url, auth: req.headers.authorization, body });
    res.writeHead(answer.status, { "content-type": "application/json" }).end(JSON.stringify(answer.body));
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  consoleUrl = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(() => void server.close());
beforeEach(() => {
  Object.assign(process.env, { STUDIO_SESSION_SECRET: SECRET, STUDIO_CONSOLE_URL: consoleUrl, STUDIO_CONSOLE_SECRET: "c".repeat(32) });
  asked = [];
  answer = { status: 200, body: { access: "acc", expires_in: 600, project: PROJECT, user: { name: "Ann" } } };
});

const ask = (path: string, cookies: Record<string, string> = {}) => new NextRequest(`${STUDIO}${path}`, { headers: { cookie: Object.entries(cookies).map(([k, v]) => `${k}=${v}`).join("; ") } });

describe("a Studio beside a console", () => {
  it("sends a visitor to the console, and swaps the code they come back with", async () => {
    const away = await proxy(ask("/p/p_one"));
    const to = new URL(away.headers.get("location")!);
    expect(to.origin + to.pathname).toBe(`${consoleUrl}/studio/authorize`);
    expect(to.searchParams.get("project")).toBe("p_one");
    const state = to.searchParams.get("state")!;
    const kept = away.cookies.getAll()[0]!;
    const [project, verifier] = kept.value.split(".");
    expect(project).toBe("p_one");
    expect(createHash("sha256").update(verifier!).digest("base64url")).toBe(to.searchParams.get("challenge"));
    expect(to.href).not.toContain(verifier);
    expect(kept).toMatchObject({ httpOnly: true, sameSite: "lax", path: "/connect" });

    const back = await connect(ask(`/connect?code=abc&state=${state}`, { [kept.name]: kept.value }));
    expect(back.headers.get("location")).toBe(`${STUDIO}/p/p_one`);
    expect(asked).toEqual([{ path: "/api/studio/session", auth: `Bearer ${"c".repeat(32)}`, body: JSON.stringify({ code: "abc", verifier }) }]);
    const cookie = (back as import("next/server").NextResponse).cookies.get(PROJECT_COOKIE)!;
    expect(cookie).toMatchObject({ httpOnly: true, path: "/p/p_one", maxAge: 600 });
    expect(await readSession(cookie.value, secret)).toMatchObject(session());
  });

  it("takes no code that this browser didn't ask for, or for another project", async () => {
    const state = "a".repeat(32);
    expect((await connect(ask(`/connect?code=abc&state=${state}`))).status).toBe(400);
    expect((await connect(ask("/connect?code=abc"))).status).toBe(400);
    expect(asked).toEqual([]);
    const other = await connect(ask(`/connect?code=abc&state=${state}`, { [`studio_connect_${state}`]: "p_two.v" }));
    expect(other.status).toBe(400);
    expect(other.headers.getSetCookie()).toEqual([]);
    answer = { status: 400, body: { error: "no" } };
    expect((await connect(ask(`/connect?code=used&state=${state}`, { [`studio_connect_${state}`]: "p_one.v" }))).status).toBe(400);
  });

  it("lets a session into its own project only", async () => {
    const cookie = { [PROJECT_COOKIE]: await signSession(secret, session()) };
    // An old admin's cookie on this address changes nothing.
    expect((await proxy(ask("/p/p_one", { ...cookie, [SESSION_COOKIE]: await signSession(secret) }))).headers.get("x-middleware-next")).toBe("1");
    expect((await proxy(ask("/p/p_one/api/token?x=1", cookie))).headers.get("x-middleware-rewrite")).toBe(`${STUDIO}/api/token?x=1`);
    expect((await proxy(ask("/p/p_two/api/token", cookie))).status).toBe(401);
    expect((await proxy(ask("/api/token", cookie))).status).toBe(401);
    expect((await proxy(ask("/p/p_two", cookie))).headers.get("location")).toContain("project=p_two");
    // An admin's session is for a Studio without a console.
    expect((await proxy(ask("/p/p_one", { [PROJECT_COOKIE]: await signSession(secret) }))).headers.get("location")).toContain(consoleUrl);
    expect((await proxy(ask("/"))).headers.get("location")).toBe(`${consoleUrl}/`);
  });

  it("stays as it was without one", async () => {
    delete process.env.STUDIO_CONSOLE_URL;
    Object.assign(process.env, { ALLEZ_URL: "ws://127.0.0.1:7880/v0/ws", ALLEZ_TOKEN_SECRET: "t", STUDIO_PASSWORD: "p" });
    expect((await proxy(ask("/"))).headers.get("location")).toBe(`${STUDIO}/login`);
    expect((await proxy(ask("/", { [SESSION_COOKIE]: await signSession(secret) }))).headers.get("x-middleware-next")).toBe("1");
    expect((await proxy(ask("/", { [SESSION_COOKIE]: await signSession(secret, session()) }))).status).toBe(307);
    expect((await proxy(ask("/api/token"))).status).toBe(401);
    expect((await connect(ask("/connect?code=abc&state=x"))).status).toBe(404);
  });
});

it("keeps each project's things apart", () => {
  expect(splitProject("/p/p_one/api/token")).toEqual({ project: "p_one", rest: "/api/token" });
  expect(splitProject("/p/../x")).toBeUndefined();
  expect([base(), storageKey("destinations")]).toEqual(["", "allez-studio:destinations"]);
  Object.assign(globalThis, { location: { pathname: "/p/p_one" } });
  expect([base(), storageKey("destinations")]).toEqual(["/p/p_one", "allez-studio:p_one:destinations"]);
  delete (globalThis as { location?: unknown }).location;
});
