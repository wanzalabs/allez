"use client";

import { Radio } from "lucide-react";
import { type FormEvent, useState } from "react";

export default function LoginPage() {
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(undefined);
    const res = await fetch("/api/login", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ password }) });
    setBusy(false);
    if (res.ok) location.assign("/");
    else setError(((await res.json().catch(() => ({}))) as { error?: string }).error ?? "couldn't sign in");
  }

  return (
    <div className="login">
      <form onSubmit={submit}>
        <span className="brand">
          <span className="mark">
            <Radio size={15} />
          </span>
          Allez Studio
        </span>
        <div style={{ display: "grid", gap: 4 }}>
          <h1 style={{ fontSize: 22 }}>Sign in</h1>
          <p className="muted">Use the admin password set for this Studio.</p>
        </div>
        <label className="field">
          <span>Password</span>
          <input className="input" type="password" autoFocus autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
        </label>
        {error && <p className="error">{error}</p>}
        <button className="btn primary lg block" disabled={busy || !password}>
          {busy ? "Signing in…" : "Sign in"}
        </button>
      </form>
    </div>
  );
}
