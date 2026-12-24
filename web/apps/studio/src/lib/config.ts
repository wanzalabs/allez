import "server-only";

/** Studio's settings, from the environment (see `.env.example`). Read on the server only. */
interface Common {
  sessionSecret: Uint8Array;
}
/** Self-hosted: one admin password, and the server's own secrets. */
export interface PasswordConfig extends Common {
  mode: "password";
  serverUrl: string;
  tokenSecret: Uint8Array;
  password: string;
  hostId: string;
  /** The server's HTTP API (outputs), and its secret (none under `allez dev`). */
  apiUrl: string;
  apiSecret: string | undefined;
}
/** Beside a console: people sign in there, and it hands out every token. No key of any project is here. */
export interface ConsoleConfig extends Common {
  mode: "console";
  consoleUrl: string;
  consoleSecret: string;
  apiUrl: string | undefined;
}

function need(name: string): string {
  const v = process.env[name];
  if (!v) throw new Error(`Studio: set ${name} (see .env.example)`);
  return v;
}

export function config(): PasswordConfig | ConsoleConfig {
  const secret = need("STUDIO_SESSION_SECRET");
  if (secret.length < 32) throw new Error("Studio: STUDIO_SESSION_SECRET must be at least 32 characters");
  const sessionSecret = new TextEncoder().encode(secret);
  if (process.env.STUDIO_CONSOLE_URL) {
    const consoleSecret = need("STUDIO_CONSOLE_SECRET");
    if (consoleSecret.length < 32) throw new Error("Studio: STUDIO_CONSOLE_SECRET must be at least 32 characters");
    return { mode: "console", sessionSecret, consoleUrl: new URL(process.env.STUDIO_CONSOLE_URL).origin, consoleSecret, apiUrl: process.env.ALLEZ_API_URL || undefined };
  }
  return {
    mode: "password",
    sessionSecret,
    serverUrl: need("ALLEZ_URL"),
    tokenSecret: new TextEncoder().encode(need("ALLEZ_TOKEN_SECRET")),
    password: need("STUDIO_PASSWORD"),
    hostId: process.env.STUDIO_HOST_ID || "studio",
    apiUrl: process.env.ALLEZ_API_URL || apiFromSignalling(need("ALLEZ_URL")),
    apiSecret: process.env.ALLEZ_API_SECRET || undefined,
  };
}

/** ws(s)://host/v0/ws → http(s)://host */
export function apiFromSignalling(url: string): string {
  const u = new URL(url);
  u.protocol = u.protocol === "wss:" ? "https:" : "http:";
  return u.origin;
}
