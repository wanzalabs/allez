"use client";

import { useChat, useParticipants, useSelf } from "@allezrtc/react";
import { MessageSquare, Send, Trash2, UserX } from "lucide-react";
import { type FormEvent, useEffect, useLayoutEffect, useRef, useState } from "react";

import { Avatar } from "@/ui/Avatar";
import { type MenuAction, MoreMenu } from "@/ui/MoreMenu";

import type { Moderate } from "./useModerate";

/** The live's comments: read, write, delete one, or remove who wrote it. */
export function Comments({ moderate }: { moderate: Moderate }) {
  const { messages, chat } = useChat();
  const people = useParticipants();
  const self = useSelf();
  const [draft, setDraft] = useState("");
  const person = (id: string) => people.find((p) => p.user_id === id);
  // Follow the newest message, unless the host scrolled up to read (then offer a jump back).
  const scroller = useRef<HTMLDivElement>(null);
  const [following, setFollowing] = useState(true);
  const [unread, setUnread] = useState(0);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    if (following) el.scrollTop = el.scrollHeight;
    else setUnread((n) => n + 1);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [messages]);
  useEffect(() => {
    if (following) setUnread(0);
  }, [following]);
  const onScroll = () => {
    const el = scroller.current;
    if (el) setFollowing(el.scrollHeight - el.scrollTop - el.clientHeight < 40);
  };
  const jump = () => {
    const el = scroller.current;
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
    setFollowing(true);
  };
  function send(e: FormEvent) {
    e.preventDefault();
    const text = draft.trim();
    if (!text) return;
    setDraft("");
    void chat.send(text);
    jump();
  }
  return (
    <div className="panel-body">
      <div className="chat-scroll" ref={scroller} onScroll={onScroll} aria-live="polite">
        {messages.length === 0 ? (
          <div className="empty-state">
            <MessageSquare size={28} />
            Comments from your viewers show up here.
          </div>
        ) : (
          messages.slice(-200).map((m) => {
            const p = person(m.from);
            const name = p?.name ?? m.from;
            const actions: MenuAction[] = [{ icon: <Trash2 size={16} />, label: "Delete comment", run: () => moderate.deleteComment(m.message_id) }];
            if (p && p.role !== "host") actions.push({ icon: <UserX size={16} />, label: `Remove ${name} from the live…`, danger: true, run: () => moderate.remove(p) });
            return (
              <div key={m.message_id} className="comment">
                <Avatar id={m.from} name={name} size={28} />
                <div className="text">
                  <b>{name}</b>
                  {(p?.role === "host" || m.from === self?.user_id) && <span className="role-tag host">Host</span>} {m.text}
                </div>
                <MoreMenu label={`More for ${name}'s comment`} actions={actions} />
              </div>
            );
          })
        )}
      </div>
      {!following && (
        <button className="btn sm primary jump-latest" onClick={jump}>
          {unread > 0 ? `${unread} new comment${unread === 1 ? "" : "s"}` : "Jump to latest"} ↓
        </button>
      )}
      <form className="composer" onSubmit={send}>
        <input className="input" aria-label="Write a comment" value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="Say something to your viewers…" maxLength={500} />
        <button className="btn primary" aria-label="Send" disabled={!draft.trim()}>
          <Send size={16} />
        </button>
      </form>
    </div>
  );
}
