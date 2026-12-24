import "server-only";

import { NextResponse } from "next/server";

import { ROOM_ID } from "./room-id";

export function badRoom(room: string): NextResponse | undefined {
  return ROOM_ID.test(room) ? undefined : NextResponse.json({ error: "bad room id" }, { status: 400 });
}

/** Output ids are the server's `eg_<hex>`. */
export const EGRESS_ID = /^eg_[A-Za-z0-9]{1,64}$/;
