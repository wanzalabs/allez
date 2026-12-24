import { ConnectionClosedError, RequestTimeoutError, ServerError } from "./errors.js";
import { SERVER_COMMAND_TYPES, SERVER_EVENT_TYPES } from "./protocol/generated/index.js";
import type { ClientNotices, Envelope, ErrorPayload, Requests, RequestType, ServerCommands, ServerCommandType, ServerEvents, ServerEventType } from "./protocol/generated/index.js";

/** A server event, typed by its message type. */
export type ServerEvent = { [K in ServerEventType]: { type: K; payload: ServerEvents[K] } }[ServerEventType];

/** A server command to answer with `SignalClient.answer`. */
export type ServerCommand = { [K in ServerCommandType]: { type: K; id: string; payload: ServerCommands[K]["request"] } }[ServerCommandType];

/** The WebSocket constructor to use (the browser's by default). */
export type WebSocketConstructor = new (url: string) => WebSocket;

/** How a `SignalClient` connects. */
export interface SignalOptions {
  /** A request's time limit (default 10 s). */
  requestTimeoutMs?: number;
  /** For tests and non-browser runtimes. */
  WebSocket?: WebSocketConstructor;
}

const EVENTS = new Set<string>(SERVER_EVENT_TYPES);
const COMMANDS = new Set<string>(SERVER_COMMAND_TYPES);

interface Pending {
  type: string;
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

/**
 * The signalling channel: JSON envelopes over one WebSocket.
 * Requests get `c-<n>` ids and resolve with their `ok` reply or reject with
 * a `ServerError`. Unknown message types are ignored (the additive rule).
 */
export class SignalClient {
  private readonly pending = new Map<string, Pending>();
  private readonly eventListeners = new Set<(event: ServerEvent) => void>();
  private readonly commandListeners = new Set<(command: ServerCommand) => void>();
  private nextId = 0;
  private closeCode: number | undefined;
  private isClosed = false;
  private readonly closedPromise: Promise<number | undefined>;
  private resolveClosed!: (code: number | undefined) => void;

  private constructor(
    private readonly socket: WebSocket,
    private readonly timeoutMs: number,
  ) {
    this.closedPromise = new Promise((resolve) => (this.resolveClosed = resolve));
    socket.onmessage = (e) => this.onFrame(String(e.data));
    socket.onclose = (e) => this.onClose(e.code);
  }

  /** Open a connection to `url` (resolves once the socket is open). */
  static connect(url: string, options: SignalOptions = {}): Promise<SignalClient> {
    const Ws = options.WebSocket ?? globalThis.WebSocket;
    if (!Ws) return Promise.reject(new ConnectionClosedError("no WebSocket in this runtime; pass options.WebSocket"));
    const socket = new Ws(url);
    return new Promise((resolve, reject) => {
      socket.onopen = () => resolve(new SignalClient(socket, options.requestTimeoutMs ?? 10_000));
      socket.onerror = () => reject(new ConnectionClosedError(`couldn't connect to ${url}`));
      socket.onclose = (e) => reject(new ConnectionClosedError(`couldn't connect to ${url}`, e.code));
    });
  }

  /** Whether the connection has closed. */
  get closed(): boolean {
    return this.isClosed;
  }

  /** Resolves with the close code once the connection closes. */
  whenClosed(): Promise<number | undefined> {
    return this.closedPromise;
  }

  /** Send request `type` and wait for its reply. */
  request<T extends RequestType>(type: T, payload: Requests[T]["request"]): Promise<Requests[T]["result"]> {
    if (this.isClosed) return Promise.reject(new ConnectionClosedError("not connected", this.closeCode));
    const id = `c-${++this.nextId}`;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new RequestTimeoutError(`${type} timed out after ${this.timeoutMs} ms`));
      }, this.timeoutMs);
      this.pending.set(id, { type, resolve: resolve as (value: unknown) => void, reject, timer });
      this.send(type, payload as unknown as Record<string, unknown>, id);
    });
  }

  /** Send a message that expects no reply. */
  notify<T extends keyof ClientNotices>(type: T, payload: ClientNotices[T]): void {
    this.send(type, payload as unknown as Record<string, unknown>);
  }

  /** Answer server command `commandId` with `ok`. */
  answer(commandId: string, payload: Record<string, unknown> = {}): void {
    this.send("ok", payload, undefined, commandId);
  }

  /** Listen to server events; returns a function that stops listening. */
  onEvent(listener: (event: ServerEvent) => void): () => void {
    this.eventListeners.add(listener);
    return () => this.eventListeners.delete(listener);
  }

  /** Listen to server commands; returns a function that stops listening. */
  onCommand(listener: (command: ServerCommand) => void): () => void {
    this.commandListeners.add(listener);
    return () => this.commandListeners.delete(listener);
  }

  /** Close the connection. */
  close(code = 1000, reason = ""): void {
    if (this.socket.readyState === 0 || this.socket.readyState === 1) this.socket.close(code, reason);
  }

  private send(t: string, d: Record<string, unknown>, id?: string, re?: string): void {
    const envelope: Envelope = { v: 0, t, ts: Date.now(), d };
    if (id) envelope.id = id;
    if (re) envelope.re = re;
    if (this.socket.readyState === 1) this.socket.send(JSON.stringify(envelope));
  }

  private onFrame(text: string): void {
    let env: Envelope;
    try {
      env = JSON.parse(text) as Envelope;
    } catch {
      return;
    }
    if (typeof env !== "object" || env === null || typeof env.t !== "string") return;
    if (env.re) return this.onReply(env.re, env);
    if (env.id && COMMANDS.has(env.t)) {
      const command = { type: env.t, id: env.id, payload: env.d } as unknown as ServerCommand;
      for (const l of [...this.commandListeners]) l(command);
      return;
    }
    if (!EVENTS.has(env.t)) return;
    const event = { type: env.t, payload: env.d } as ServerEvent;
    for (const l of [...this.eventListeners]) {
      try {
        l(event);
      } catch (e) {
        console.error("allez: an event listener threw", e);
      }
    }
  }

  private onReply(re: string, env: Envelope): void {
    const p = this.pending.get(re);
    if (!p) return;
    this.pending.delete(re);
    clearTimeout(p.timer);
    if (env.t === "error") {
      const e = env.d as unknown as ErrorPayload;
      p.reject(new ServerError(e.code, e.message, e.reason, e.retry_after_ms ?? undefined));
    } else {
      p.resolve(env.d);
    }
  }

  private onClose(code: number): void {
    if (this.isClosed) return;
    this.isClosed = true;
    this.closeCode = code;
    for (const p of this.pending.values()) {
      clearTimeout(p.timer);
      p.reject(new ConnectionClosedError(`connection closed during ${p.type}`, code));
    }
    this.pending.clear();
    this.resolveClosed(code);
  }
}
