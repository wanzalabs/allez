import type { Participant, Track } from "@allezrtc/client";
import { expect, it } from "vitest";

import { hostsOnAir, sendingOf } from "../src/lib/live";

const person = (user_id: string, role: Participant["role"], idx: number) => ({ user_id, role, idx, name: user_id }) as Participant;
const track = (owner: string, source: Track["source"], paused = false, kind: Track["kind"] = source === "microphone" ? "audio" : "video") => ({ track_id: `${owner}-${source}`, owner, source, kind, paused }) as Track;

it("is live while a host sends something, muted or not", () => {
  const people = [person("b", "host", 3), person("a", "host", 1), person("guest", "cohost", 2), person("watcher", "host", 4)];
  expect(hostsOnAir(people, [])).toEqual([]);
  expect(hostsOnAir(people, [track("guest", "camera")]), "guests alone don't make a live").toEqual([]);
  expect(hostsOnAir(people, [track("watcher", "camera", false, "data")])).toEqual([]);
  expect(hostsOnAir(people, [track("b", "camera"), track("a", "microphone", true)]).map((p) => p.user_id)).toEqual(["a", "b"]);
});

it("tells muted from not sent", () => {
  const tracks = [track("g", "microphone", true), track("g", "camera"), track("x", "screen")];
  expect(sendingOf("g", tracks)).toEqual({ mic: false, camera: true, screen: false });
  expect(sendingOf("x", tracks)).toEqual({ screen: true });
});
