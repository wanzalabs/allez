import type { Requests, RequestType } from "../protocol/generated/index.js";

/** What a room feature needs from its room. */
export interface RoomPort {
  /** Your user id, once joined. */
  selfId(): string | undefined;
  request<T extends RequestType>(type: T, payload: Requests[T]["request"]): Promise<Requests[T]["result"]>;
  /** Resolves once connected again (rejects after `timeoutMs` or if the room ends). */
  untilConnected(timeoutMs: number): Promise<void>;
}
