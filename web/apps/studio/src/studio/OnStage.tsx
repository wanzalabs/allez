"use client";

import type { Participant } from "@allezrtc/client";
import { useParticipants, useSelf, useTracks } from "@allezrtc/react";
import { Mic, MicOff, MonitorUp, UserMinus, UserX, Users, VideoOff } from "lucide-react";

import { hostsOnAir, sendingOf } from "@/lib/live";
import { Avatar } from "@/ui/Avatar";
import { MoreMenu } from "@/ui/MoreMenu";

import type { Moderate } from "./useModerate";

/** Who's on stage: the hosts on air, then the guests, whom the host can mute or remove. */
export function OnStage({ moderate }: { moderate: Moderate }) {
  const self = useSelf();
  const people = useParticipants();
  const tracks = useTracks();
  const hosts = hostsOnAir(people, tracks);
  const guests = people.filter((p) => p.role === "cohost").sort((a, b) => a.idx - b.idx);
  const heard = guests.some((p) => sendingOf(p.user_id, tracks).mic);
  return (
    <>
      <div className="subhead row">
        On stage ({hosts.length + guests.length})
        {guests.length > 0 && (
          <button className="btn sm" onClick={heard ? moderate.muteAll : moderate.askAllToUnmute} title={heard ? "Mute every guest" : "Every guest is muted. They choose to unmute."}>
            {heard ? <MicOff size={14} /> : <Mic size={14} />} {heard ? "Mute all" : "Ask all to unmute"}
          </button>
        )}
      </div>
      {hosts.map((p) => (
        <div key={p.user_id} className="row-item">
          <Avatar id={p.user_id} name={p.name} />
          <span className="who">
            <b>{p.name}</b>
            <span className="role-tag host">{p.user_id === self?.user_id ? "You" : "Host"}</span>
          </span>
        </div>
      ))}
      {guests.length === 0 && (
        <div className="empty-state" style={{ padding: 20 }}>
          <Users size={24} />
          No guests yet. Invite viewers from the Viewers tab.
        </div>
      )}
      {guests.map((p) => (
        <Guest key={p.user_id} p={p} sending={sendingOf(p.user_id, tracks)} moderate={moderate} />
      ))}
    </>
  );
}

function Guest({ p, sending, moderate }: { p: Participant; sending: ReturnType<typeof sendingOf>; moderate: Moderate }) {
  return (
    <div className="row-item">
      <Avatar id={p.user_id} name={p.name} />
      <span className="who">
        <b>{p.name}</b>
        <span className="role-tag">Guest</span>
      </span>
      {sending.screen && <MonitorUp size={16} className="faint" aria-label="Sharing a screen" />}
      <button className="icon-btn sm" onClick={() => (sending.mic ? moderate.mute(p) : moderate.askUnmute(p))} aria-label={sending.mic ? `Mute ${p.name}` : `Ask ${p.name} to unmute`} title={sending.mic ? "Mute" : "Muted. Ask to unmute"}>
        {sending.mic ? <Mic size={16} /> : <MicOff size={16} />}
      </button>
      <MoreMenu
        label={`More for ${p.name}`}
        actions={[
          { icon: <VideoOff size={16} />, label: sending.screen ? "Turn off camera and screen" : "Turn off camera", disabled: !sending.camera && !sending.screen, run: () => moderate.cameraOff(p) },
          { icon: <UserMinus size={16} />, label: "Remove from stage", run: () => moderate.offStage(p) },
          { icon: <UserX size={16} />, label: "Remove from the live…", danger: true, run: () => moderate.remove(p) },
        ]}
      />
    </div>
  );
}
