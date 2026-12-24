"use client";

import { MoreVertical } from "lucide-react";
import { type CSSProperties, type ReactNode, useEffect, useState } from "react";

import { useMenu } from "./useMenu";

export interface MenuAction {
  icon: ReactNode;
  label: string;
  /** Ends or removes something. */
  danger?: boolean;
  disabled?: boolean;
  run: () => void;
}

/** Room an open menu needs below its button (px); with less, it opens upwards. */
const ROW = 40;

/** The three dots at the end of a row, and what they offer. */
export function MoreMenu({ label, actions }: { label: string; actions: MenuAction[] }) {
  const { open, setOpen, box, button, close, onKeyDown } = useMenu();
  // Fixed: the lists it sits in scroll, and would cut it off.
  const [at, setAt] = useState<CSSProperties>({});
  useEffect(() => {
    if (!open) return;
    const shut = () => setOpen(false);
    window.addEventListener("scroll", shut, true);
    window.addEventListener("resize", shut);
    return () => {
      window.removeEventListener("scroll", shut, true);
      window.removeEventListener("resize", shut);
    };
  }, [open, setOpen]);
  function toggle() {
    const r = button.current!.getBoundingClientRect();
    const up = r.bottom + actions.length * ROW + 20 > window.innerHeight;
    setAt({ right: window.innerWidth - r.right, ...(up ? { top: "auto", bottom: window.innerHeight - r.top + 4 } : { top: r.bottom + 4 }) });
    setOpen((o) => !o);
  }
  return (
    <div className="menu-wrap more" ref={box}>
      <button ref={button} type="button" className="icon-btn sm" onClick={toggle} aria-haspopup="menu" aria-expanded={open} aria-label={label} title="More">
        <MoreVertical size={16} />
      </button>
      {open && (
        <div className="menu fixed" role="menu" aria-label={label} style={at} onKeyDown={onKeyDown}>
          {actions.map((a) => (
            <button
              key={a.label}
              type="button"
              className={`menu-item${a.danger ? " danger" : ""}`}
              role="menuitem"
              tabIndex={-1}
              disabled={a.disabled}
              onClick={() => {
                close();
                a.run();
              }}
            >
              <span className="tick">{a.icon}</span>
              <span>{a.label}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
