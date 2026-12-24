import type { ErrorCode } from "./protocol/generated/index.js";

/** Base class of every error this SDK throws. */
export class AllezError extends Error {
  override name = "AllezError";
}

/** The server refused a request (`error` reply). */
export class ServerError extends AllezError {
  override name = "ServerError";

  constructor(
    /** The protocol's error code. */
    readonly code: ErrorCode,
    message: string,
    /** A machine-readable sub-reason, such as `banned`. */
    readonly reason?: string,
    /** When rate limited: how long to wait. */
    readonly retryAfterMs?: number,
  ) {
    super(message);
  }
}

/** A request got no reply in time. */
export class RequestTimeoutError extends AllezError {
  override name = "RequestTimeoutError";
}

/** The connection closed (with the WebSocket close code, if any). */
export class ConnectionClosedError extends AllezError {
  override name = "ConnectionClosedError";

  constructor(
    message: string,
    readonly closeCode?: number,
  ) {
    super(message);
  }
}
