import type { Track } from "../protocol/generated/index.js";
import type { ServerEvent } from "../signal.js";

/** A publisher's track, across republishes (a reconnect gives it a new id). */
export const keyOf = (t: Pick<Track, "owner" | "source">): string => `${t.owner}/${t.source}`;

/** Every track published in the room (audio, video, data), by id. */
export class TrackList {
  private readonly map = new Map<string, Track>();

  get all(): ReadonlyMap<string, Track> {
    return this.map;
  }

  get(trackId: string): Track | undefined {
    return this.map.get(trackId);
  }

  /** The current track of a publisher and source. */
  byKey(key: string): Track | undefined {
    for (const t of this.map.values()) if (keyOf(t) === key) return t;
    return undefined;
  }

  /** A snapshot replaces everything. */
  reset(tracks: readonly Track[]): void {
    this.map.clear();
    for (const t of tracks) this.map.set(t.track_id, t);
  }

  /** Apply a server event; whether the list changed. */
  onEvent(event: ServerEvent): boolean {
    switch (event.type) {
      case "track.published":
        this.map.set(event.payload.track.track_id, event.payload.track);
        return true;
      case "track.unpublished":
        return this.map.delete(event.payload.track_id);
      case "track.updated": {
        const t = this.map.get(event.payload.track_id);
        if (!t) return false;
        const { track_id: _id, rev: _rev, ...changes } = event.payload;
        this.map.set(t.track_id, { ...t, ...changes });
        return true;
      }
      case "participant.left": {
        let changed = false;
        for (const [id, t] of this.map) if (t.owner === event.payload.user_id) changed = this.map.delete(id) || changed;
        return changed;
      }
      default:
        return false;
    }
  }
}
