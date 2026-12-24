import type { Snapshot } from "../protocol/generated/index.js";
import type { ServerEvent, SignalClient } from "../signal.js";
import { Publisher } from "./publisher.js";
import type { RemoteTrack } from "./remote-track.js";
import { type DeviceFactory, MediaSession } from "./session.js";
import { Subscriber } from "./subscriber.js";
import { TrackList } from "./track-list.js";

/** A room's media: the track list, what you send and what you receive. One media session per connection. */
export class RoomMedia {
  readonly tracks = new TrackList();
  readonly publisher: Publisher;
  readonly subscriber: Subscriber;
  private session: MediaSession | undefined;

  constructor(
    private readonly deviceFactory: DeviceFactory | undefined,
    selfId: () => string | undefined,
    autoSubscribe: boolean,
    private readonly notify: { tracks: () => void; remote: (t: RemoteTrack) => void; local: () => void; remotes: () => void },
  ) {
    this.publisher = new Publisher(notify.local);
    this.subscriber = new Subscriber(this.tracks, selfId, autoSubscribe, notify.remote, notify.remotes);
  }

  /** This connection's media session. */
  get current(): MediaSession | undefined {
    return this.session;
  }

  /** A new connection (before its join state is applied). */
  attach(signal: SignalClient, reconnect: boolean): void {
    this.session?.dispose();
    this.session = new MediaSession(signal, this.deviceFactory);
    this.publisher.attach(signal, this.session, reconnect);
    this.subscriber.attach(signal, this.session);
  }

  /** The join's state is applied: the track list is current. */
  start(snapshot: Snapshot | undefined): void {
    if (snapshot) {
      this.tracks.reset(snapshot.tracks);
      this.notify.tracks();
    }
    this.subscriber.start();
  }

  onEvent(event: ServerEvent): void {
    if (this.tracks.onEvent(event)) this.notify.tracks();
    this.publisher.onEvent(event);
    this.subscriber.onEvent(event);
  }

  /** The connection ended for good. */
  detach(): void {
    this.publisher.detach();
    this.subscriber.detach();
    this.session?.dispose();
    this.session = undefined;
  }
}
