"use client";

import { createContext, type ReactNode, useCallback, useContext, useState } from "react";

interface Toast {
  id: number;
  body: ReactNode;
}

const ToastContext = createContext<(body: (close: () => void) => ReactNode, ms?: number) => () => void>(() => () => undefined);

/** Toasts in the top-right, under the header (join requests, people arriving). */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const show = useCallback((body: (close: () => void) => ReactNode, ms = 6000) => {
    const id = Date.now() + Math.random();
    const close = () => setToasts((t) => t.filter((x) => x.id !== id));
    setToasts((t) => [...t.slice(-3), { id, body: body(close) }]);
    if (ms > 0) setTimeout(close, ms);
    return close;
  }, []);
  return (
    <ToastContext.Provider value={show}>
      {children}
      <div className="toasts" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className="toast">
            {t.body}
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

/** Shows a toast; returns a way to close it early. */
export const useToast = () => useContext(ToastContext);
