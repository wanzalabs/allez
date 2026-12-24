import assert from "node:assert/strict";
import { createHmac } from "node:crypto";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { after, before, test } from "node:test";

process.env.ALLEZ_TOKEN_SECRET = "a-secret-only-for-this-test-0123456789";

// A stand-in for the Allez server.
const rooms = new Set<string>();
const live = createServer(async (request, response) => {
  const id = decodeURIComponent(request.url!.split("/")[3] ?? "");
  if (request.method === "POST") {
    let text = "";
    for await (const chunk of request) text += chunk;
    rooms.add(JSON.parse(text).room_id);
    response.writeHead(201).end("{}");
  } else if (rooms.has(id)) {
    response.end(JSON.stringify({ room: { started_at: 1 }, counts: { viewers: 2, cohosts: 1 } }));
  } else {
    response.writeHead(404).end("{}");
  }
});

const listen = (server: ReturnType<typeof createServer>) =>
  new Promise<string>((done) => server.listen(0, "127.0.0.1", () => done(`http://127.0.0.1:${(server.address() as AddressInfo).port}`)));

let backend: ReturnType<typeof createServer>;
let url: string;

before(async () => {
  process.env.ALLEZ_API_URL = await listen(live);
  backend = (await import("./index.ts")).server;
  url = await listen(backend);
});
after(() => {
  live.close();
  backend.close();
});

async function call(method: string, path: string, session?: string, body?: unknown) {
  const answer = await fetch(url + path, {
    method,
    headers: session ? { authorization: `Bearer ${session}` } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  return { status: answer.status, body: await answer.json() };
}
const signIn = async (name: string, coach: boolean) => (await call("POST", "/sign-in", undefined, { name, coach })).body.session as string;

function claims(token: string) {
  const [head, body, signature] = token.split(".") as [string, string, string];
  const good = createHmac("sha256", process.env.ALLEZ_TOKEN_SECRET!).update(`${head}.${body}`).digest("base64url");
  assert.equal(signature, good);
  return JSON.parse(Buffer.from(body, "base64url").toString());
}

test("nobody gets in without signing in", async () => {
  assert.equal((await call("GET", "/classes")).status, 401);
  assert.equal((await call("POST", "/classes/strength/token", "made-up")).status, 401);
  assert.equal((await call("POST", "/sign-in", undefined, { name: " " })).status, 400);
});

test("a class opens with its coach, and the backend decides the roles", async () => {
  const member = await signIn("Aoife", false);
  const coach = await signIn("Darren", true);

  assert.deepEqual(await call("POST", "/classes/strength/token", member), { status: 409, body: { error: "not_live" } });
  assert.equal((await call("POST", "/classes/strength/start", member)).status, 403);
  assert.equal((await call("POST", "/classes/strength/start", coach)).status, 200);

  const forMember = claims((await call("POST", "/classes/strength/token", member)).body.token);
  const forCoach = claims((await call("POST", "/classes/strength/token", coach)).body.token);
  assert.deepEqual([forMember.role, forCoach.role], ["audience", "host"]);
  assert.equal(forMember.room, forCoach.room);
  assert.ok(!forMember.caps.includes("moderate"));

  const list = (await call("GET", "/classes", member)).body;
  assert.deepEqual([list[0].live, list[0].people, list[1].live], [true, 3, false]);
});

test("an ended class starts again in a new room", async () => {
  const coach = await signIn("Darren", true);
  await call("POST", "/classes/engine/start", coach);
  const first = claims((await call("POST", "/classes/engine/token", coach)).body.token).room;
  await call("POST", "/classes/engine/start", coach); // still live: the same
  assert.equal(claims((await call("POST", "/classes/engine/token", coach)).body.token).room, first);
  rooms.delete(first);
  await call("POST", "/classes/engine/start", coach);
  assert.notEqual(claims((await call("POST", "/classes/engine/token", coach)).body.token).room, first);
});

test("the same person keeps their id, and their name can be looked up", async () => {
  const [first, second] = [await signIn("Darren", true), await signIn("Darren", true)];
  await call("POST", "/classes/mobility/start", first);
  const ids = await Promise.all([first, second].map(async (s) => claims((await call("POST", "/classes/mobility/token", s)).body.token).sub));
  assert.equal(ids[0], ids[1]);
  assert.deepEqual((await call("GET", `/users/${ids[0]}`, first)).body, { name: "Darren" });
  assert.equal((await call("GET", `/users/${ids[0]}`)).status, 401);
  assert.equal((await call("GET", "/users/nobody", first)).status, 404);
});

test("unknown addresses and classes", async () => {
  const member = await signIn("Aoife", false);
  assert.equal((await call("GET", "/nothing", member)).status, 404);
  assert.equal((await call("POST", "/classes/nothing/token", member)).status, 404);
});

test("a token names its key, when the server has several projects", async () => {
  const { joinToken } = await import("./live.ts");
  const kid = (token: string) => JSON.parse(Buffer.from(token.split(".")[0]!, "base64url").toString()).kid;
  const token = () => joinToken({ id: "a", name: "Aoife" }, "strength", "audience");
  assert.equal(kid(token()), undefined);
  process.env.ALLEZ_TOKEN_KEY_ID = "school-1";
  try {
    assert.equal(kid(token()), "school-1");
  } finally {
    delete process.env.ALLEZ_TOKEN_KEY_ID;
  }
});
