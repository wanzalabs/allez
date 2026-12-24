import { Room, type RoomOptions } from "@allezrtc/client";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";

const RoomContext = createContext<Room | undefined>(undefined);

/** Make `room` the room of everything inside (hooks and components). */
export function RoomProvider({ room, children }: { room: Room; children?: ReactNode }) {
  return <RoomContext.Provider value={room}>{children}</RoomContext.Provider>;
}

/** The room from the nearest `RoomProvider`. */
export function useRoom(): Room {
  const room = useContext(RoomContext);
  if (!room) throw new Error("useRoom: no RoomProvider above this component");
  return room;
}

/** The room from the nearest `RoomProvider`, if any. */
export function useMaybeRoom(): Room | undefined {
  return useContext(RoomContext);
}

/** What `useConnect` reports. */
export interface Connection {
  room: Room | undefined;
  /** Why the first join failed, if it did. */
  error: Error | undefined;
}

/**
 * Create a room, connect while mounted (and while `enabled`), and leave on
 * unmount. Options are read when it (re)connects: pass a new `key` (such
 * as the room id) to reconnect with new ones.
 */
export function useConnect(options: RoomOptions | undefined, key: string = options?.url ?? ""): Connection {
  const [state, setState] = useState<Connection>({ room: undefined, error: undefined });
  useEffect(() => {
    if (!options) return;
    const room = new Room(options);
    let cancelled = false;
    setState({ room, error: undefined });
    const joined = room.connect().catch((e: unknown) => {
      if (!cancelled) setState({ room, error: e instanceof Error ? e : new Error(String(e)) });
    });
    return () => {
      cancelled = true;
      // Unmounted while joining (StrictMode does this): leave once joined.
      void joined.finally(() => room.leave());
    };
    // Options are taken when `key` changes, not on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, options === undefined]);
  return state;
}
