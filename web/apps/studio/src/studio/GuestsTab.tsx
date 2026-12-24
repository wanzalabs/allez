"use client";

import { useInvites, useParticipants, useRoom, useSelf } from "@allezrtc/react";
import { UserPlus } from "lucide-react";

import { Avatar } from "@/ui/Avatar";

import { OnStage } from "./OnStage";
import type { Moderate } from "./useModerate";

/** Requests to join (accept or decline), then who's on stage and who was invited. */
export function GuestsTab({ moderate }: { moderate: Moderate }) {
  const room = useRoom();
  const self = useSelf();
  const people = useParticipants();
  const requests = useInvites().filter((i) => i.kind === "cohost_request" && i.from !== self?.user_id);
  const pending = useInvites().filter((i) => i.kind === "cohost_invite" && i.from === self?.user_id);
  const name = (id: string) => people.find((p) => p.user_id === id)?.name ?? id;
  return (
    <div className="panel-body">
      <div className="list">
        <div className="subhead">Requests to join ({requests.length})</div>
        {requests.length === 0 && <p className="faint" style={{ padding: "0 8px 8px" }}>Viewers can ask to join you on stage.</p>}
        {requests.map((i) => (
          <div key={i.invite_id} className="row-item">
            <Avatar id={i.from} name={name(i.from)} />
            <span className="who">
              <b>{name(i.from)}</b>
              {i.message && <div className="faint">“{i.message}”</div>}
            </span>
            <button className="btn sm ghost" onClick={() => void room.cohost.refuse(i.invite_id)}>
              Decline
            </button>
            <button className="btn sm primary" onClick={() => void room.cohost.accept(i.invite_id)}>
              Accept
            </button>
          </div>
        ))}
        <OnStage moderate={moderate} />
        {pending.length > 0 && <div className="subhead">Invited, waiting ({pending.length})</div>}
        {pending.map((i) => (
          <div key={i.invite_id} className="row-item">
            <UserPlus size={16} className="faint" />
            <span className="who">{name(i.to ?? "")}</span>
            <button className="btn sm ghost" onClick={() => void room.cohost.cancel(i.invite_id)}>
              Cancel
            </button>
          </div>
        ))}
      </div>
      <div />
    </div>
  );
}
