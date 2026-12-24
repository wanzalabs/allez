"use client";

import { useInvites, useParticipants, useSelf } from "@allezrtc/react";
import { Eye, MessageSquare, UserX, Users } from "lucide-react";
import { useState } from "react";

import { Avatar } from "@/ui/Avatar";
import { MoreMenu } from "@/ui/MoreMenu";

import { Comments } from "./Comments";
import { GuestsTab } from "./GuestsTab";
import { type Moderate, useModerate } from "./useModerate";

type Tab = "comments" | "guests" | "viewers";

/** Comments, guests (requests and who's on stage) and viewers, as tabs. */
export function RightPanel({ report }: { report: (problem: string) => void }) {
  const moderate = useModerate(report);
  const [tab, setTab] = useState<Tab>("comments");
  const self = useSelf();
  const requests = useInvites().filter((i) => i.kind === "cohost_request" && i.from !== self?.user_id).length;
  const viewers = useParticipants().filter((p) => p.role === "audience").length;
  const tabs: [Tab, React.ReactNode, string, number][] = [
    ["comments", <MessageSquare key="c" size={16} />, "Comments", 0],
    ["guests", <Users key="g" size={16} />, "Guests", requests],
    ["viewers", <Eye key="v" size={16} />, `Viewers ${viewers}`, 0],
  ];
  return (
    <aside className="panel">
      <div className="panel-tabs" role="tablist">
        {tabs.map(([id, icon, label, badge]) => (
          <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)}>
            {icon}
            {label}
            {badge > 0 && <span className="count">{badge}</span>}
          </button>
        ))}
      </div>
      {tab === "comments" && <Comments moderate={moderate} />}
      {tab === "guests" && <GuestsTab moderate={moderate} />}
      {tab === "viewers" && <Viewers moderate={moderate} />}
      {moderate.dialog}
    </aside>
  );
}

function Viewers({ moderate }: { moderate: Moderate }) {
  const viewers = useParticipants()
    .filter((p) => p.role === "audience")
    .sort((a, b) => a.name.localeCompare(b.name));
  return (
    <div className="panel-body">
      <div className="list">
        {viewers.length === 0 ? (
          <div className="empty-state">
            <Eye size={28} />
            No viewers yet.
          </div>
        ) : (
          viewers.map((p) => (
            <div key={p.user_id} className="row-item">
              <Avatar id={p.user_id} name={p.name} />
              <span className="who">
                <b>{p.name}</b>
              </span>
              <button className="btn sm" onClick={() => moderate.invite(p)}>
                Invite to stage
              </button>
              <MoreMenu label={`More for ${p.name}`} actions={[{ icon: <UserX size={16} />, label: "Remove from the live…", danger: true, run: () => moderate.remove(p) }]} />
            </div>
          ))
        )}
      </div>
      <div />
    </div>
  );
}
