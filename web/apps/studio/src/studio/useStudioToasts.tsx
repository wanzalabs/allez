"use client";

import type { Room } from "@allezrtc/client";
import { AlertTriangle } from "lucide-react";
import { useCallback, useEffect } from "react";

import { Avatar } from "@/ui/Avatar";
import { useToast } from "@/ui/Toasts";

/**
 * Pop a toast when someone asks to join the stage (accept right there), when
 * an invitation is answered, and when something goes wrong: `error` is also
 * in the sidebar, which may be scrolled away. Returns a way to report more.
 */
export function useStudioToasts(room: Room, error: string | undefined): (problem: string) => void {
  const toast = useToast();
  const report = useCallback(
    (problem: string) =>
      toast(
        () => (
          <>
            <AlertTriangle size={18} style={{ flex: "none" }} aria-hidden />
            <span>{problem}</span>
          </>
        ),
        10_000,
      ),
    [toast],
  );
  useEffect(() => {
    if (error) report(error);
  }, [error, report]);
  useEffect(() => {
    const name = (id: string) => room.participants.get(id)?.name ?? id;
    // Requests on screen: once settled (here, by another host, or by the
    // server) they must not offer Accept any more.
    const asking = new Map<string, () => void>();
    const offs = [
      room.on("invite.created", ({ invite }) => {
        if (invite.kind !== "cohost_request" || invite.from === room.self?.user_id) return;
        const close = toast(
          (close) => (
            <>
              <Avatar id={invite.from} name={name(invite.from)} />
              <span style={{ flex: 1 }}>
                <b>{name(invite.from)}</b> wants to join you on stage
              </span>
              <button className="btn sm ghost" onClick={() => void room.cohost.refuse(invite.invite_id).finally(close)}>
                Decline
              </button>
              <button className="btn sm primary" onClick={() => void room.cohost.accept(invite.invite_id).finally(close)}>
                Accept
              </button>
            </>
          ),
          15_000,
        );
        asking.set(invite.invite_id, close);
      }),
      room.on("inviteClosed", (c) => {
        asking.get(c.inviteId)?.();
        if (asking.delete(c.inviteId)) return;
        if (c.status === "refused" && c.by && c.by !== room.self?.user_id) toast(() => <span>{name(c.by!)} declined your invitation</span>);
      }),
    ];
    return () => offs.forEach((off) => off());
  }, [room, toast]);
  return report;
}
