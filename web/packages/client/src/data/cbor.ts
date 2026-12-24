/**
 * The CBOR subset data frames use (RFC 8949): integers, floats, strings,
 * bytes, arrays, maps with string keys, booleans, null. Same as the Dart SDK.
 */

/** A value CBOR carries. */
export type CborValue = null | boolean | number | bigint | string | Uint8Array | CborValue[] | { [key: string]: CborValue } | Map<CborValue, CborValue>;

export class CborError extends Error {}

const text = new TextEncoder();
const untext = new TextDecoder("utf-8", { fatal: true });

class Writer {
  private buf = new Uint8Array(64);
  private view = new DataView(this.buf.buffer);
  pos = 0;

  private room(n: number): void {
    if (this.pos + n <= this.buf.length) return;
    const next = new Uint8Array(Math.max(this.buf.length * 2, this.pos + n));
    next.set(this.buf);
    this.buf = next;
    this.view = new DataView(next.buffer);
  }

  byte(b: number): void {
    this.room(1);
    this.buf[this.pos++] = b;
  }

  bytes(b: Uint8Array): void {
    this.room(b.length);
    this.buf.set(b, this.pos);
    this.pos += b.length;
  }

  head(major: number, n: number | bigint): void {
    const m = major << 5;
    if (typeof n === "bigint" || n >= 0x1_0000_0000) {
      this.byte(m | 27);
      this.room(8);
      this.view.setBigUint64(this.pos, BigInt(n));
      this.pos += 8;
    } else if (n < 24) this.byte(m | n);
    else if (n < 0x100) {
      this.byte(m | 24);
      this.byte(n);
    } else if (n < 0x10000) {
      this.byte(m | 25);
      this.room(2);
      this.view.setUint16(this.pos, n);
      this.pos += 2;
    } else {
      this.byte(m | 26);
      this.room(4);
      this.view.setUint32(this.pos, n);
      this.pos += 4;
    }
  }

  float(f: number): void {
    this.byte(0xfb);
    this.room(8);
    this.view.setFloat64(this.pos, f);
    this.pos += 8;
  }

  done(): Uint8Array {
    return this.buf.slice(0, this.pos);
  }
}

function write(w: Writer, v: unknown): void {
  if (v === null || v === undefined) return w.byte(0xf6);
  if (typeof v === "boolean") return w.byte(v ? 0xf5 : 0xf4);
  if (typeof v === "bigint") return v >= 0n ? w.head(0, v) : w.head(1, -1n - v);
  if (typeof v === "number") {
    if (Number.isSafeInteger(v)) return v >= 0 ? w.head(0, v) : w.head(1, -1 - v);
    return w.float(v);
  }
  if (typeof v === "string") {
    const b = text.encode(v);
    w.head(3, b.length);
    return w.bytes(b);
  }
  if (v instanceof Uint8Array) {
    w.head(2, v.length);
    return w.bytes(v);
  }
  if (Array.isArray(v)) {
    w.head(4, v.length);
    for (const e of v) write(w, e);
    return;
  }
  const entries = v instanceof Map ? [...v.entries()] : typeof v === "object" ? Object.entries(v as object).filter(([, x]) => x !== undefined) : undefined;
  if (!entries) throw new CborError(`can't encode a ${typeof v}`);
  w.head(5, entries.length);
  for (const [k, x] of entries) {
    write(w, k);
    write(w, x);
  }
}

/** Encode a value. */
export function encode(value: unknown): Uint8Array {
  const w = new Writer();
  write(w, value);
  return w.done();
}

class Reader {
  pos = 0;
  private readonly view: DataView;

  constructor(private readonly bytes: Uint8Array) {
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }

  private need(n: number): number {
    if (this.pos + n > this.bytes.length) throw new CborError("truncated");
    const at = this.pos;
    this.pos += n;
    return at;
  }

  private arg(info: number): number | bigint {
    if (info < 24) return info;
    if (info === 24) return this.bytes[this.need(1)]!;
    if (info === 25) return this.view.getUint16(this.need(2));
    if (info === 26) return this.view.getUint32(this.need(4));
    if (info === 27) {
      const big = this.view.getBigUint64(this.need(8));
      return big <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(big) : big;
    }
    throw new CborError(`unsupported length ${info}`);
  }

  private len(info: number): number {
    const n = this.arg(info);
    if (typeof n === "bigint") throw new CborError("too long");
    return n;
  }

  read(): CborValue {
    const b = this.bytes[this.need(1)]!;
    const major = b >> 5;
    const info = b & 0x1f;
    switch (major) {
      case 0:
        return this.arg(info);
      case 1: {
        const n = this.arg(info);
        return typeof n === "bigint" ? -1n - n : -1 - n;
      }
      case 2: {
        const n = this.len(info);
        return this.bytes.slice(this.need(n), this.pos);
      }
      case 3: {
        const n = this.len(info);
        return untext.decode(this.bytes.subarray(this.need(n), this.pos));
      }
      case 4: {
        const n = this.len(info);
        const out: CborValue[] = [];
        for (let i = 0; i < n; i++) out.push(this.read());
        return out;
      }
      case 5: {
        const n = this.len(info);
        const pairs: [CborValue, CborValue][] = [];
        for (let i = 0; i < n; i++) pairs.push([this.read(), this.read()]);
        // String keys become a plain object; anything else stays a Map.
        if (pairs.every(([k]) => typeof k === "string")) return Object.fromEntries(pairs) as { [key: string]: CborValue };
        return new Map(pairs);
      }
      case 7:
        switch (info) {
          case 20:
            return false;
          case 21:
            return true;
          case 22:
          case 23:
            return null;
          case 25:
            return half(this.view.getUint16(this.need(2)));
          case 26:
            return this.view.getFloat32(this.need(4));
          case 27:
            return this.view.getFloat64(this.need(8));
          default:
            throw new CborError(`simple value ${info}`);
        }
      default:
        throw new CborError(`major type ${major}`);
    }
  }
}

function half(h: number): number {
  const exp = (h >> 10) & 0x1f;
  const mant = h & 0x3ff;
  const sign = h & 0x8000 ? -1 : 1;
  if (exp === 0) return sign * mant * 2 ** -24;
  if (exp === 31) return mant === 0 ? sign * Infinity : NaN;
  return sign * (1 + mant / 1024) * 2 ** (exp - 15);
}

/** Decode one value (trailing bytes are an error). */
export function decode(bytes: Uint8Array): CborValue {
  const r = new Reader(bytes);
  const v = r.read();
  if (r.pos !== bytes.length) throw new CborError("trailing bytes");
  return v;
}

/** Base64 without Node's Buffer. */
export function toBase64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

export function fromBase64(b64: string): Uint8Array {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}
