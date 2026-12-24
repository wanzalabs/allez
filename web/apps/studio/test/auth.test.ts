import { decodeJwt, jwtVerify } from "jose";
import { describe, expect, it } from "vitest";

import { readSession, sameSecret, signSession } from "../src/lib/session";
import { ROOM_ID } from "../src/lib/room-id";
import { hostToken } from "../src/lib/token";

const key = (s: string) => new TextEncoder().encode(s);

describe("admin sessions", () => {
  it("accept their own signature until they expire, nothing else", async () => {
    const secret = key("s".repeat(32));
    const token = await signSession(secret);
    expect(await readSession(token, secret)).toMatchObject({ kind: "admin" });
    expect(await readSession(token, key("x".repeat(32)))).toBeUndefined();
    expect(await readSession(await signSession(secret, { kind: "admin" }, Date.now() - 13 * 3600_000), secret)).toBeUndefined();
    expect(await readSession(undefined, secret)).toBeUndefined();
    expect(await readSession("not.a.jwt", secret)).toBeUndefined();
  });

  it("compare passwords fully", () => {
    expect(sameSecret("correct horse", "correct horse")).toBe(true);
    expect(sameSecret("correct horse", "correct hors")).toBe(false);
    expect(sameSecret("", "x")).toBe(false);
  });
});

describe("host tokens", () => {
  it("carry the claims the server reads, signed with its secret", async () => {
    const secret = key("t".repeat(40));
    const token = await hostToken(secret, { hostId: "studio", name: "Ada", room: "friday-show", now: 1_000_000_000 });
    const { protectedHeader } = await jwtVerify(token, secret, { currentDate: new Date(1_000_000_000) });
    expect(protectedHeader.alg).toBe("HS256");
    expect(decodeJwt(token)).toEqual({ iss: "allez-studio", sub: "studio", name: "Ada", room: "friday-show", role: "host", iat: 1_000_000, exp: 1_003_600 });
  });

  it("refuse room ids that aren't plain", () => {
    for (const ok of ["dev", "friday-show", "a.b_c-1"]) expect(ROOM_ID.test(ok)).toBe(true);
    for (const bad of ["", "-x", "a b", "../x", "x".repeat(65), "room?x"]) expect(ROOM_ID.test(bad)).toBe(false);
  });
});
