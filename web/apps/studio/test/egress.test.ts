import type { Egress } from "@allezrtc/client";
import { describe, expect, it } from "vitest";

import { othersRecordings, outputRequest } from "../src/lib/egress";

describe("output requests", () => {
  it("record everyone on stage, unless one person is asked for", () => {
    expect(outputRequest({ kind: "record", orientation: "portrait" })).toEqual({ type: "composite", layout: "scene", orientation: "portrait" });
    expect(outputRequest({ kind: "record", orientation: "landscape", only: "ann" })).toEqual({ type: "composite", layout: "scene", orientation: "landscape", tracks: ["ann"] });
  });

  it("never fall back to everyone when the person is missing or malformed", () => {
    for (const only of ["", null, 7, ["ann"]]) expect(outputRequest({ kind: "record", only })).toHaveProperty("error");
  });

  it("restream only to RTMP, always with everyone", () => {
    expect(outputRequest({ kind: "rtmp", url: "rtmps://a.example/live/key", only: "ann" })).toEqual({ type: "rtmp", rtmp_url: "rtmps://a.example/live/key", layout: "scene", orientation: "landscape" });
    expect(outputRequest({ kind: "rtmp", url: "http://a.example" })).toHaveProperty("error");
    expect(outputRequest({ kind: "hls" })).toHaveProperty("error");
  });
});

it("finds recordings it didn't start, and a failed one", () => {
  const out = (egress_id: string, status: string, type = "composite") => ({ egress_id, status, type }) as Egress;
  const { running, failed } = othersRecordings([out("mine", "active"), out("rooms", "starting"), out("old", "complete"), out("bad", "failed"), out("yt", "active", "rtmp")], new Set(["mine"]));
  expect([running.map((o) => o.egress_id), failed.map((o) => o.egress_id)]).toEqual([["rooms"], ["bad"]]);
});
