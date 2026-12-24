"use client";

import { Download, Loader2 } from "lucide-react";
import { useEffect, useState } from "react";

import { base } from "@/lib/paths";

/** The live's recording on the summary: "Processing…" until the server has saved it, then a download. */
export function RecordingDownload({ room, id, title }: { room: string; id: string; title: string }) {
  const url = `${base()}/api/rooms/${encodeURIComponent(room)}/outputs/${id}/files/composite.mp4`;
  const [state, setState] = useState<{ ready: boolean; size?: number; gaveUp?: boolean }>({ ready: false });
  useEffect(() => {
    let stop = false;
    const started = Date.now();
    const check = async () => {
      const r = await fetch(url, { method: "HEAD" }).catch(() => undefined);
      if (stop) return;
      if (r?.ok) return setState({ ready: true, size: Number(r.headers.get("x-file-size") ?? 0) });
      // Joining the parts takes seconds; give up after five minutes.
      if (Date.now() - started > 300_000) return setState({ ready: false, gaveUp: true });
      setTimeout(() => void check(), 2000);
    };
    void check();
    return () => {
      stop = true;
    };
  }, [url]);
  return (
    <div className="download">
      <span style={{ display: "grid" }}>
        <b>{title}</b>
        <span className="faint">{state.ready ? `MP4 · ${((state.size ?? 0) / 1e6).toFixed(1)} MB` : state.gaveUp ? "Not available. Check the server's egress folder." : "Processing…"}</span>
      </span>
      {state.ready ? (
        <a className="btn primary" href={url} download>
          <Download size={16} /> Download
        </a>
      ) : (
        !state.gaveUp && <Loader2 size={18} className="spin" />
      )}
    </div>
  );
}
