"use client";

import type { Participant } from "@allezrtc/client";
import { useRoom } from "@allezrtc/react";
import { type ReactNode, useCallback, useMemo, useState } from "react";

import { Dialog } from "@/ui/Dialog";
import { useToast } from "@/ui/Toasts";

/** The longest a ban may be (ms); a room that ends takes its bans with it. */
const LONGEST_BAN = 7 * 24 * 3_600_000;

/**
 * What a host does to others: mute, camera off, off the stage, out of the
 * live. Someone muted can unmute themselves, and be asked to; for good is
 * what removing is for. Render `dialog` once.
 */
export function useModerate(report: (problem: string) => void) {
  const room = useRoom();
  const toast = useToast();
  const [removing, setRemoving] = useState<Participant>();
  const run = useCallback((what: string, call: Promise<unknown>, then?: string) => void call.then(() => then && toast(() => <span>{then}</span>), (e: unknown) => report(`${what}: ${e instanceof Error ? e.message : String(e)}`)), [report, toast]);
  const actions = useMemo(
    () => ({
      mute: (p: Participant) => run(`Couldn't mute ${p.name}`, room.moderation.mute(p.user_id, "audio", true)),
      cameraOff: (p: Participant) => run(`Couldn't turn off ${p.name}'s camera`, room.moderation.mute(p.user_id, "video", true)),
      muteAll: () => run("Couldn't mute everyone", room.moderation.muteAll("audio", undefined, true), "All guests are muted. They can unmute themselves."),
      askUnmute: (p: Participant) => run(`Couldn't ask ${p.name}`, room.moderation.askUnmute("audio", p.user_id), `Asked ${p.name} to unmute.`),
      askAllToUnmute: () => run("Couldn't ask everyone", room.moderation.askUnmute("audio"), "Asked all guests to unmute."),
      offStage: (p: Participant) => run(`Couldn't remove ${p.name} from the stage`, room.moderation.setRole(p.user_id, "audience")),
      invite: (p: Participant) => run(`Couldn't invite ${p.name}`, room.cohost.invite(p.user_id)),
      deleteComment: (id: string) => run("Couldn't delete the comment", room.chat.delete(id)),
      remove: setRemoving,
    }),
    [room, run],
  );
  const dialog: ReactNode = removing && (
    <RemoveDialog
      name={removing.name}
      close={() => setRemoving(undefined)}
      remove={(keepOut) => {
        setRemoving(undefined);
        run(`Couldn't remove ${removing.name}`, room.moderation.kick(removing.user_id, keepOut ? { banMs: LONGEST_BAN } : {}), `${removing.name} was removed.`);
      }}
    />
  );
  return { ...actions, dialog };
}

export type Moderate = ReturnType<typeof useModerate>;

function RemoveDialog({ name, close, remove }: { name: string; close: () => void; remove: (keepOut: boolean) => void }) {
  const [keepOut, setKeepOut] = useState(false);
  return (
    <Dialog title={`Remove ${name} from the live?`} onClose={close}>
      <p className="muted">They are disconnected right away.</p>
      <label className="check">
        <input type="checkbox" checked={keepOut} onChange={(e) => setKeepOut(e.target.checked)} />
        Don't let them come back to this live
      </label>
      <div className="actions">
        <button className="btn ghost" onClick={close} autoFocus>
          Cancel
        </button>
        <button className="btn live" onClick={() => remove(keepOut)}>
          Remove
        </button>
      </div>
    </Dialog>
  );
}
