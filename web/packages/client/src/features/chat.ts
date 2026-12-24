import { ConnectionClosedError, AllezError, RequestTimeoutError } from "../errors.js";
import type { ChatMessage, Snapshot } from "../protocol/generated/index.js";
import type { ServerEvent } from "../signal.js";
import type { RoomPort } from "./port.js";

/** How many recent messages are kept. */
export const MAX_CHAT = 200;

/**
 * Room chat. Messages appear when the server broadcasts them (your own
 * included), so everyone sees the same order.
 */
export class Chat {
  private list: ChatMessage[] = [];

  constructor(
    private readonly port: RoomPort,
    private readonly changed: (messages: readonly ChatMessage[]) => void,
  ) {}

  /** Recent messages, oldest first. */
  get messages(): readonly ChatMessage[] {
    return this.list;
  }

  /**
   * Send a message; resolves with its id. A send cut off by a dropped
   * connection is retried once after reconnecting, with the same
   * idempotency key, so it's never lost or doubled.
   */
  async send(text: string, options: { replyTo?: string; mentions?: string[] } = {}): Promise<string> {
    const payload = {
      text,
      client_msg_id: crypto.randomUUID(),
      ...(options.replyTo ? { reply_to: options.replyTo } : {}),
      ...(options.mentions?.length ? { mentions: options.mentions } : {}),
    };
    try {
      return (await this.port.request("chat.send", payload)).message_id;
    } catch (e) {
      if (!(e instanceof ConnectionClosedError) && !(e instanceof RequestTimeoutError) && !(e instanceof AllezError && e.message === "not connected")) throw e;
      await this.port.untilConnected(30_000);
      return (await this.port.request("chat.send", payload)).message_id;
    }
  }

  /** Delete a message (moderators). */
  async delete(messageId: string): Promise<void> {
    await this.port.request("chat.delete", { message_id: messageId });
  }

  /** Delete every message (moderators). */
  async clear(): Promise<void> {
    await this.port.request("chat.clear", {});
  }

  /** Load up to `limit` messages older than the oldest held; resolves whether there are older ones still. */
  async loadOlder(limit = 50): Promise<boolean> {
    const oldest = this.list[0];
    const reply = await this.port.request("chat.history", { limit, ...(oldest ? { before: oldest.message_id } : {}) });
    const have = new Set(this.list.map((m) => m.message_id));
    const older = reply.messages.filter((m) => !have.has(m.message_id));
    if (older.length) {
      this.list = [...older, ...this.list];
      this.changed(this.list);
    }
    return reply.has_more;
  }

  /** @internal */
  reset(snapshot: Snapshot): void {
    this.list = snapshot.chat_tail.slice(-MAX_CHAT);
    this.changed(this.list);
  }

  /** @internal */
  onEvent(event: ServerEvent): void {
    switch (event.type) {
      case "chat.message":
        if (this.list.some((m) => m.message_id === event.payload.message_id)) return;
        this.list = [...this.list, event.payload].slice(-MAX_CHAT);
        break;
      case "chat.deleted":
        this.list = this.list.filter((m) => m.message_id !== event.payload.message_id);
        break;
      case "chat.cleared":
        this.list = [];
        break;
      default:
        return;
    }
    this.changed(this.list);
  }
}
