import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";

import { afterAll, beforeAll, expect, it } from "vitest";

import { fileSize } from "../src/lib/file-size";

let server: Server;
let base = "";

// "/stored" answers as the server does once a recording is in storage, and
// "/bucket" as storage does: its signed link is for GET.
beforeAll(async () => {
  server = createServer((req, res) => {
    if (req.url === "/stored") return res.writeHead(302, { location: `${base}/bucket` }).end();
    if (req.url === "/bucket" && (req.method !== "GET" || req.headers.authorization)) return res.writeHead(403).end();
    if (req.url === "/bucket" && req.headers.range) return res.writeHead(206, { "content-range": "bytes 0-0/4096", "content-length": 1 }).end("x");
    if (req.url === "/local") return res.writeHead(200, { "content-length": 2048 }).end();
    res.writeHead(req.url === "/broken" ? 500 : 404).end();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(() => void server.close());

const at = (path: string) => fileSize(() => fetch(base + path, { method: "HEAD", redirect: "manual", headers: { authorization: "Bearer secret" } }));

it("finds a stored recording behind its signed link, and one still on the server", async () => {
  expect(await at("/stored")).toEqual({ status: 200, size: 4096 });
  expect(await at("/local")).toEqual({ status: 200, size: 2048 });
});

it("says when there's nothing to download", async () => {
  expect(await at("/none")).toEqual({ status: 404 });
  expect(await at("/broken")).toEqual({ status: 502 });
  expect(await fileSize(() => Promise.reject(new Error("down")))).toEqual({ status: 502 });
});
