"use client";

import type { Egress } from "@allezrtc/client";
import { Check, ChevronDown, Circle, Square } from "lucide-react";
import { useEffect, useState } from "react";

import { useMenu } from "@/ui/useMenu";

import { clock } from "./Summary";
import type { RecordScope } from "./types";
import { running } from "./useOutputs";

interface Scope {
  scope: RecordScope;
  label: string;
  hint: string;
  button: string;
}

/** `host`: another host's name, when they are on air and this Studio isn't. */
const scopes = (host: string | undefined): Scope[] => [
  { scope: "everyone", label: "Everyone on stage", hint: "Hosts, guests and shared screens", button: "Record" },
  { scope: "host", label: "Host only", hint: `${host ? `${host}'s` : "Your"} camera, screen and microphone`, button: "Record host" },
];

/**
 * Record: a red "REC 0:12" while recording; click to
 * stop. The arrow beside it chooses who is recorded, and doesn't start it.
 */
export function RecordButton({ recording, canRecord, host, start, stop }: { recording: Egress | undefined; canRecord: boolean; host: string | undefined; start: (scope: RecordScope) => void; stop: () => void }) {
  const [now, setNow] = useState(Date.now());
  const [scope, setScope] = useState<RecordScope>("everyone");
  const on = running(recording);
  useEffect(() => {
    if (!on) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [on]);
  const choices = scopes(host);
  const chosen = choices.find((s) => s.scope === scope)!;
  if (on && recording) {
    return (
      <button className="btn rec on" onClick={stop} title={`Recording: ${chosen.label.toLowerCase()}. Click to stop.`}>
        <Square size={12} fill="currentColor" /> REC {recording.status === "starting" ? "…" : clock(now - recording.started_at)}
      </button>
    );
  }
  return (
    <div className="split">
      <button className="btn rec" onClick={() => start(scope)} disabled={!canRecord} title={canRecord ? `Record as one video: ${chosen.label.toLowerCase()}` : "The room isn't live yet"}>
        <Circle size={12} fill="currentColor" /> {chosen.button}
      </button>
      <ScopeMenu choices={choices} scope={scope} choose={setScope} />
    </div>
  );
}

function ScopeMenu({ choices, scope, choose }: { choices: Scope[]; scope: RecordScope; choose: (s: RecordScope) => void }) {
  const { open, setOpen, box, button, close, onKeyDown } = useMenu();
  return (
    <div className="menu-wrap" ref={box}>
      <button ref={button} className="btn split-arrow" onClick={() => setOpen((o) => !o)} aria-haspopup="menu" aria-expanded={open} aria-label="Who to record" title="Who to record">
        <ChevronDown size={14} />
      </button>
      {open && (
        <div className="menu" role="menu" aria-label="Who to record" onKeyDown={onKeyDown}>
          {choices.map((s) => (
            <button
              key={s.scope}
              className="menu-item"
              role="menuitemradio"
              aria-checked={s.scope === scope}
              tabIndex={-1}
              onClick={() => {
                choose(s.scope);
                close();
              }}
            >
              <span className="tick">{s.scope === scope && <Check size={16} />}</span>
              <span>
                {s.label}
                <small>{s.hint}</small>
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
