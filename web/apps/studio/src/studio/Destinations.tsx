"use client";

import type { Egress } from "@allezrtc/client";
import { Plus, Radio, Trash2 } from "lucide-react";
import { type FormEvent, useState } from "react";

import { Dialog } from "@/ui/Dialog";

import { running } from "./useOutputs";
import { type Destination, keyOf, type Platform, PLATFORMS, setKey } from "./destinationStore";

const STATUS: Record<string, { label: string; cls: string }> = {
  starting: { label: "Connecting", cls: "pending" },
  active: { label: "Live", cls: "live" },
  stopping: { label: "Stopping", cls: "pending" },
  failed: { label: "Error", cls: "error" },
};

/**
 * Restream destinations: each with a status and a switch; going live starts
 * the switched-on ones. In a live the switch says whether it's being sent.
 * `others` are restreams that weren't started here.
 */
export function Destinations({ list, outputOf, others, busy, live, stop, toggle, add, remove }: { list: Destination[]; outputOf: (d: Destination) => Egress | undefined; others: Egress[]; busy: string[]; live: boolean; stop: (id: string) => void; toggle: (d: Destination) => void; add: (d: Destination, key: string) => void; remove: (d: Destination) => void }) {
  const [adding, setAdding] = useState(false);
  return (
    <div style={{ display: "grid", gap: 8 }}>
      <div className="section-title">Destinations</div>
      {list.length === 0 && <p className="faint" style={{ fontSize: 13 }}>Restream to YouTube, Twitch, Facebook or any RTMP server during the live.</p>}
      {list.map((d) => {
        const out = outputOf(d);
        const status = out ? STATUS[out.status] : undefined;
        const starting = busy.includes(d.id);
        const on = live ? starting || running(out) : d.enabled;
        const needsKey = d.platform !== "custom" && !keyOf(d.id);
        return (
          <div key={d.id} className={`source${on ? "" : " off"}`}>
            <span className="ico">
              <Radio size={16} />
            </span>
            <span className="label">
              <b>{d.name}</b>
              <span title={out?.error}>{needsKey ? "Stream key needed" : status ? <span className={`chip ${status.cls}`}>{status.label}</span> : live ? "Off" : PLATFORMS[d.platform].label}</span>
            </span>
            <span className="row-actions">
              <button className={`switch${on ? " on" : ""}`} role="switch" aria-checked={on} aria-label={`Send to ${d.name}`} onClick={() => toggle(d)} disabled={(needsKey && !on) || starting || out?.status === "stopping"}>
                <span />
              </button>
              <button className="icon-btn" onClick={() => remove(d)} aria-label={`Remove ${d.name}`} title="Remove" disabled={starting || (!!status && out?.status !== "failed")}>
                <Trash2 size={15} />
              </button>
            </span>
          </div>
        );
      })}
      {others.map((o) => (
        <div key={o.egress_id} className="source">
          <span className="ico">
            <Radio size={16} />
          </span>
          <span className="label">
            <b>Another restream</b>
            <span>Not started in this Studio</span>
          </span>
          <button className="btn sm" onClick={() => stop(o.egress_id)}>
            Stop
          </button>
        </div>
      ))}
      <button className="btn" onClick={() => setAdding(true)}>
        <Plus size={16} /> Add destination
      </button>
      {adding && (
        <AddDestination
          close={() => setAdding(false)}
          add={(d, key) => {
            add(d, key);
            setAdding(false);
          }}
        />
      )}
    </div>
  );
}

function AddDestination({ close, add }: { close: () => void; add: (d: Destination, key: string) => void }) {
  const [platform, setPlatform] = useState<Platform>("youtube");
  const [server, setServer] = useState(PLATFORMS.youtube.server);
  const [key, setKeyValue] = useState("");
  const [name, setName] = useState("");
  const valid = /^rtmps?:\/\/\S+$/.test(server) && (platform === "custom" || key.trim().length > 0);
  function submit(e: FormEvent) {
    e.preventDefault();
    if (!valid) return;
    const d: Destination = { id: crypto.randomUUID(), name: name.trim() || PLATFORMS[platform].label, platform, server: server.trim(), enabled: true };
    add(d, key.trim());
  }
  return (
    <Dialog title="Add a destination" onClose={close}>
      <form style={{ display: "grid", gap: 14 }} onSubmit={submit}>
        <label className="field">
          <span>Platform</span>
          <select
            className="select"
            value={platform}
            onChange={(e) => {
              const p = e.target.value as Platform;
              setPlatform(p);
              setServer(PLATFORMS[p].server);
            }}
          >
            {(Object.keys(PLATFORMS) as Platform[]).map((p) => (
              <option key={p} value={p}>
                {PLATFORMS[p].label}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Name</span>
          <input className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder={PLATFORMS[platform].label} maxLength={40} />
        </label>
        <label className="field">
          <span>Server URL</span>
          <input className="input" value={server} onChange={(e) => setServer(e.target.value)} placeholder="rtmp://…" spellCheck={false} />
        </label>
        <label className="field">
          <span>Stream key</span>
          <input className="input" type="password" autoComplete="off" value={key} onChange={(e) => setKeyValue(e.target.value)} spellCheck={false} />
          <span className="faint">{PLATFORMS[platform].keyHelp}. Kept for this browser session only.</span>
        </label>
        <div className="actions">
          <button type="button" className="btn ghost" onClick={close}>
            Cancel
          </button>
          <button className="btn primary" disabled={!valid}>
            Add destination
          </button>
        </div>
      </form>
    </Dialog>
  );
}

export { setKey };
