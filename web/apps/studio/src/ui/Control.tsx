"use client";

import type { ReactNode } from "react";

/** A round media control with its label underneath: red when switched off, accent when active. */
export function Control({ icon, label, off, active, level, onClick, disabled, title }: { icon: ReactNode; label: string; off?: boolean; active?: boolean; level?: number; onClick?: () => void; disabled?: boolean; title?: string }) {
  return (
    <button type="button" className={`control${off ? " off" : ""}${active ? " active" : ""}`} onClick={onClick} disabled={disabled} title={title ?? label} aria-pressed={off === undefined && active === undefined ? undefined : !!(active || !off)}>
      <span className="disc">
        {icon}
        {level !== undefined && <span className="level" style={{ opacity: Math.min(1, level * 1.6) }} />}
      </span>
      {label}
    </button>
  );
}
