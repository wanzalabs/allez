"use client";

import { type KeyboardEvent, useEffect, useRef, useState } from "react";

/** A button's menu: open, close (Escape, Tab, a click elsewhere) and the arrow keys. */
export function useMenu() {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const items = box.current?.querySelectorAll<HTMLElement>(ITEMS);
    ([...(items ?? [])].find((i) => i.getAttribute("aria-checked") === "true") ?? items?.[0])?.focus();
    const away = (e: MouseEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [open]);

  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") return close();
    if (e.key === "Tab") return setOpen(false);
    const items = [...(box.current?.querySelectorAll<HTMLElement>(ITEMS) ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 }[e.key];
    if (to === undefined || items.length === 0) return;
    e.preventDefault();
    items[(to + items.length) % items.length]?.focus();
  };
  return { open, setOpen, box, button, close, onKeyDown };
}

const ITEMS = '[role^="menuitem"]:not(:disabled)';
