import { AllezError } from "../errors.js";
import type { Invite, InviteStatus, Snapshot } from "../protocol/generated/index.js";
import type { ServerEvent } from "../signal.js";
import type { RoomPort } from "./port.js";

/** An invitation closed: how, and by whom (undefined: the server, such as a timeout). */
export interface InviteClosed {
  inviteId: string;
  status: InviteStatus;
  by?: string;
  reason?: string;
}

/**
 * Co-hosting: ask to go on camera, invite others, answer. The server
 * decides: an accepted invitation changes the role, and everyone gets
 * `role.changed`.
 */
export class Cohost {
  private readonly map = new Map<string, Invite>();

  constructor(
    private readonly port: RoomPort,
    private readonly changed: (invites: ReadonlyMap<string, Invite>) => void,
    private readonly closed: (closed: InviteClosed) => void,
  ) {}

  /** Pending invitations you can see (yours, ones for you, ones you may answer). */
  get invites(): ReadonlyMap<string, Invite> {
    return this.map;
  }

  /** As audience, ask to co-host. Resolves with the invitation id (an existing pending request is returned again). */
  async request(message?: string): Promise<string> {
    return (await this.port.request("invite.create", { kind: "cohost_request", ...(message ? { message } : {}) })).invite.invite_id;
  }

  /** Invite an audience member to co-host (needs the `invite` capability). */
  async invite(userId: string, message?: string): Promise<string> {
    return (await this.port.request("invite.create", { kind: "cohost_invite", to: userId, ...(message ? { message } : {}) })).invite.invite_id;
  }

  /** Accept an invitation. Resolves with its final status: `accepted`, or `failed` when the co-host limit is reached. */
  async accept(inviteId: string): Promise<InviteStatus> {
    return (await this.port.request("invite.respond", { invite_id: inviteId, accept: true })).invite.status;
  }

  /** Refuse an invitation. */
  async refuse(inviteId: string): Promise<InviteStatus> {
    return (await this.port.request("invite.respond", { invite_id: inviteId, accept: false })).invite.status;
  }

  /** Withdraw an invitation you sent. */
  async cancel(inviteId: string): Promise<InviteStatus> {
    return (await this.port.request("invite.cancel", { invite_id: inviteId })).invite.status;
  }

  /** As a co-host, go back to watching. The server stops your camera, microphone and screen. */
  async stepDown(): Promise<void> {
    const self = this.port.selfId();
    if (!self) throw new AllezError("not connected");
    await this.port.request("role.set", { user_id: self, role: "audience" });
  }

  /** @internal */
  reset(snapshot: Snapshot): void {
    this.map.clear();
    for (const i of snapshot.invites) this.map.set(i.invite_id, i);
    this.changed(this.map);
  }

  /** @internal */
  onEvent(event: ServerEvent): void {
    if (event.type === "invite.created") {
      this.map.set(event.payload.invite.invite_id, event.payload.invite);
      this.changed(this.map);
    } else if (event.type === "invite.updated") {
      const { invite_id, status, by, reason } = event.payload;
      this.map.delete(invite_id);
      this.changed(this.map);
      this.closed({ inviteId: invite_id, status, ...(by && by !== "server" ? { by } : {}), ...(reason ? { reason } : {}) });
    }
  }
}
