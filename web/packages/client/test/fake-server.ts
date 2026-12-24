import { type WebSocket, WebSocketServer } from "ws";

export interface Frame {
  v: number;
  t: string;
  id?: string;
  re?: string | null;
  ts: number;
  d: Record<string, unknown>;
}

/** Answers a client frame: frames to send back (or nothing). */
export type Handler = (frame: Frame, socket: WebSocket) => Frame[] | void;

export const ok = (re: string, d: Record<string, unknown> = {}): Frame => ({ v: 0, t: "ok", re, ts: Date.now(), d });
export const fail = (re: string, code: string, message: string, reason?: string): Frame => ({ v: 0, t: "error", re, ts: Date.now(), d: { code, message, ...(reason ? { reason } : {}) } });
export const event = (t: string, d: Record<string, unknown>): Frame => ({ v: 0, t, ts: Date.now(), d });

/** A tiny allez-shaped server for tests. */
export class FakeServer {
  readonly received: Frame[] = [];
  readonly sockets: WebSocket[] = [];
  private readonly wss: WebSocketServer;

  private constructor(wss: WebSocketServer, private handler: Handler) {
    this.wss = wss;
    wss.on("connection", (socket) => {
      this.sockets.push(socket);
      socket.on("message", (data) => {
        const frame = JSON.parse(String(data)) as Frame;
        this.received.push(frame);
        for (const out of this.handler(frame, socket) ?? []) socket.send(JSON.stringify(out));
      });
    });
  }

  static async start(handler: Handler): Promise<FakeServer> {
    const wss = new WebSocketServer({ host: "127.0.0.1", port: 0 });
    await new Promise<void>((resolve) => wss.once("listening", () => resolve()));
    return new FakeServer(wss, handler);
  }

  get url(): string {
    const address = this.wss.address();
    return `ws://127.0.0.1:${typeof address === "object" && address ? address.port : 0}`;
  }

  /** Push a frame to the latest connection. */
  push(frame: Frame): void {
    this.sockets.at(-1)?.send(JSON.stringify(frame));
  }

  of(type: string): Frame[] {
    return this.received.filter((f) => f.t === type);
  }

  async stop(): Promise<void> {
    for (const s of this.sockets) s.terminate();
    await new Promise<void>((resolve) => this.wss.close(() => resolve()));
  }
}

export async function until(what: string, check: () => boolean, ms = 2000): Promise<void> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (check()) return;
    await new Promise((r) => setTimeout(r, 5));
  }
  throw new Error(`never: ${what}`);
}
