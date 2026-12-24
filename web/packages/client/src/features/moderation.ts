import type { MediaKindAV, MediaMuteAllRequestRolesItem } from "../protocol/generated/index.js";
import type { RoomPort } from "./port.js";

/**
 * Moderation: roles, kick, mute, end the room. The server enforces it:
 * without the capability a call fails with a `forbidden` `ServerError`.
 */
export class Moderation {
  constructor(private readonly port: RoomPort) {}

  /** Make an audience member a co-host, or a co-host audience (the server stops a demoted user's camera and mic). */
  async setRole(userId: string, role: "cohost" | "audience"): Promise<void> {
    await this.port.request("role.set", { user_id: userId, role });
  }

  /** Remove `userId`. With `banMs` they can't rejoin until it has passed. */
  async kick(userId: string, options: { reason?: string; banMs?: number } = {}): Promise<void> {
    await this.port.request("participant.kick", { user_id: userId, ...(options.reason ? { reason: options.reason } : {}), ...(options.banMs ? { ban_ms: options.banMs } : {}) });
  }

  /** Mute someone's audio or video (camera and screen) at once. Unless `allowUnmute`, they can't turn it back on; call again with it to lift that. */
  async mute(userId: string, kind: MediaKindAV, allowUnmute = false): Promise<void> {
    await this.port.request("media.mute", { user_id: userId, kind, allow_unmute: allowUnmute });
  }

  /** Mute everyone with one of `roles` (never the host or yourself). */
  async muteAll(kind: MediaKindAV, roles: MediaMuteAllRequestRolesItem[] = ["cohost", "audience"], allowUnmute = false): Promise<void> {
    await this.port.request("media.mute_all", { kind, roles, allow_unmute: allowUnmute });
  }

  /** Ask `userId` to turn their audio or video on; without one, everyone who may send it and has it off, but the hosts. They get `media.unmute_asked`: nobody can switch on someone else's microphone or camera. */
  async askUnmute(kind: MediaKindAV, userId?: string): Promise<void> {
    await this.port.request("media.ask_unmute", { kind, ...(userId ? { user_id: userId } : {}) });
  }

  /** End the room for everyone (needs `room:end`). */
  async endRoom(): Promise<void> {
    await this.port.request("room.end", {});
  }
}
