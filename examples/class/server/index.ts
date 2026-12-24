// The backend of the example app: who is signed in, which classes exist, and
// who gets into which room. It keeps everything in memory.
import { createHash, randomBytes } from "node:crypto";
import { createServer, type IncomingMessage } from "node:http";
import { fileURLToPath } from "node:url";
import { createRoom, getRoom, joinToken } from "./live.ts";

type User = { id: string; name: string; coach: boolean };
type Class = { id: string; title: string; coach: string; time: string; minutes: number; run: number };

const classes: Class[] = [
  { id: "strength", title: "Strength & Conditioning", coach: "Darren", time: "18:00", minutes: 45, run: 0 },
  { id: "mobility", title: "Morning Mobility", coach: "Eoin", time: "07:30", minutes: 30, run: 0 },
  { id: "engine", title: "Engine Room", coach: "Aoife", time: "19:15", minutes: 40, run: 0 },
];

const sessions = new Map<string, User>();
const users = new Map<string, User>();

/** An answer that isn't a success. */
class Problem extends Error {
  readonly status: number;
  constructor(status: number, code: string) {
    super(code);
    this.status = status;
  }
}

/** Every run of a class gets a room of its own: an ended room is over. */
const roomOf = (c: Class) => `${c.id}-${started}-${c.run}`;
const started = Date.now().toString(36);

function userOf(request: IncomingMessage): User {
  const user = sessions.get(request.headers.authorization?.replace("Bearer ", "") ?? "");
  if (!user) throw new Problem(401, "signed_out");
  return user;
}

function classOf(id: string): Class {
  const found = classes.find((c) => c.id === id);
  if (!found) throw new Problem(404, "no_such_class");
  return found;
}

async function readJson(request: IncomingMessage): Promise<Record<string, unknown>> {
  let text = "";
  for await (const chunk of request) {
    text += chunk;
    if (text.length > 10_000) throw new Problem(413, "too_large");
  }
  try {
    return JSON.parse(text || "{}");
  } catch {
    throw new Problem(400, "bad_json");
  }
}

/** Where the app finds the media server: next to this one, unless set. */
function liveUrl(request: IncomingMessage): string {
  if (process.env.ALLEZ_PUBLIC_URL) return process.env.ALLEZ_PUBLIC_URL;
  const { hostname } = new URL(`http://${request.headers.host ?? "127.0.0.1"}`);
  return `ws://${hostname}:7880/v0/ws`;
}

async function answer(request: IncomingMessage): Promise<unknown> {
  const [, area, id, action] = (request.url ?? "/").split("?")[0]!.split("/");
  const route = [request.method, area, id && ":id", action].filter(Boolean).join(" ");

  if (route === "POST sign-in") {
    // Your app has a real sign-in here. This one believes everybody, and
    // whoever has the same name is the same person.
    const { name, coach } = await readJson(request);
    if (typeof name !== "string" || !name.trim() || name.length > 40) throw new Problem(400, "bad_name");
    const session = randomBytes(24).toString("base64url");
    const who = `${coach === true ? "coach" : "member"}:${name.trim()}`;
    const id = createHash("sha256").update(who).digest("hex").slice(0, 16);
    const user = { id, name: name.trim(), coach: coach === true };
    sessions.set(session, user);
    users.set(id, user);
    return { session, ...user };
  }

  // For messages of people who left: the room doesn't know their names.
  if (route === "GET users :id") {
    userOf(request);
    const user = users.get(id!);
    if (!user) throw new Problem(404, "no_such_user");
    return { name: user.name };
  }

  if (route === "GET classes") {
    userOf(request);
    return Promise.all(
      classes.map(async ({ run, ...info }) => {
        const live = await getRoom(roomOf({ run, ...info }));
        return { ...info, live: live !== null, people: live ? Math.max(0, live.people) : 0 };
      }),
    );
  }

  // The coach opens the class.
  if (route === "POST classes :id start") {
    const user = userOf(request);
    const wanted = classOf(id!);
    if (!user.coach) throw new Problem(403, "coaches_only");
    if (!(await getRoom(roomOf(wanted)))) {
      wanted.run++;
      wanted.coach = user.name;
      await createRoom(roomOf(wanted));
    }
    return {};
  }

  // The backend decides the role. The app only says which class.
  if (route === "POST classes :id token") {
    const user = userOf(request);
    const room = roomOf(classOf(id!));
    if (!(await getRoom(room))) throw new Problem(409, "not_live");
    return { url: liveUrl(request), token: joinToken(user, room, user.coach ? "host" : "audience") };
  }

  throw new Problem(404, "not_found");
}

export const server = createServer((request, response) => {
  answer(request).then(
    (body) => response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(body)),
    (error: unknown) => {
      const status = error instanceof Problem ? error.status : 500;
      if (status === 500) console.error(error);
      const code = error instanceof Problem ? error.message : "server_error";
      response.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify({ error: code }));
    },
  );
});

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (!process.env.ALLEZ_TOKEN_SECRET) {
    console.error("Set ALLEZ_TOKEN_SECRET to the secret of your Allez server. See the README.");
    process.exit(1);
  }
  const port = Number(process.env.PORT ?? 8080);
  server.listen(port, () => console.log(`Live Class backend on http://localhost:${port}`));
}
