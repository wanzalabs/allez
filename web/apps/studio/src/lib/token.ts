import { SignJWT } from "jose";

/** An Allez join token for the Studio host (the server's claims: iss, sub, name, room, role, iat, exp). */
export function hostToken(secret: Uint8Array, opts: { hostId: string; name: string; room: string; ttlSeconds?: number; now?: number }): Promise<string> {
  const iat = Math.floor((opts.now ?? Date.now()) / 1000);
  return new SignJWT({ name: opts.name, room: opts.room, role: "host" })
    .setProtectedHeader({ alg: "HS256", typ: "JWT" })
    .setIssuer("allez-studio")
    .setSubject(opts.hostId)
    .setIssuedAt(iat)
    .setExpirationTime(iat + (opts.ttlSeconds ?? 3600))
    .sign(secret);
}
