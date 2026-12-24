/** Greys only: the UI is black and white. */
const COLORS = ["#3a3a3a", "#4a4a4a", "#2e2e2e", "#575757", "#404040"];

/** Initials on a colour picked from the id (stable per person). */
export function Avatar({ id, name, size = 32 }: { id: string; name: string; size?: number }) {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  const initials = name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]!.toUpperCase()).join("") || "?";
  return (
    <span className="avatar" style={{ background: COLORS[h % COLORS.length], width: size, height: size, fontSize: size / 2.7 }} aria-hidden>
      {initials}
    </span>
  );
}
