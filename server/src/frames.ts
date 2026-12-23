/** What travels between a device and the relay (`docs/protocol.md` §8 and §12.3). */

import { DecodeError, decode, encode, type Value } from "./cbor";

export const Frame = {
  challenge: 1,
  authenticate: 2,
  welcome: 3,
  order: 10,
  orderAccepted: 11,
  orderRefused: 12,
  send: 20,
  receive: 21,
  delivered: 22,
  caughtUp: 23,
  stored: 24,
  refused: 25,
  requestPart: 26,
  withdraw: 27,
  storeEntries: 30,
  fetchEntries: 31,
  storeAnnouncements: 32,
  fetchAnnouncements: 33,
  entriesStored: 34,
  entries: 35,
  announcements: 36,
  pairing: 40,
  setup: 100,
  recover: 110,
  recoverRead: 111,
  recoveredEntries: 112,
} as const;

/** Why the relay closes a connection. */
export const Close = {
  done: 1000,
  invalidFrame: 4000,
  refused: 4001,
  tooSlow: 4002,
  replaced: 4003,
  revoked: 4004,
  tooMany: 4005,
  peerLeft: 4006,
} as const;

/** Why the relay does not keep a packet. */
export const Refusal = { noRecipient: 0, full: 1 } as const;

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;

export const Limits = {
  /** Every part of a packet has this size, except the last one. */
  partSize: 2 ** 20,
  /** The largest item, its padding and that of its packet. */
  parts: 128,
  /** What a device may let wait, in parts, for the whole network: the free plan stores 1 GB. */
  waitingParts: 640,
  packetsPerDevice: 1000,
  recipients: 32,
  devices: 64,
  lifetime: 7 * DAY,
  /** How many packets are sent before the device confirms the first one. */
  window: 8,
  entrySize: 80 * 1024,
  entriesPerDevice: 4096,
  announcements: 9,
  announcementSize: 1024,
  /** Any frame but those that carry a part or a whole book. */
  frameSize: 2 ** 20 + 4096,
  recoverFrameSize: 2 ** 24,
  pairingFrameSize: 2 ** 16 + 256,
  pairingBytes: 2 ** 24,
  pairingLifetime: 2 * MINUTE,
  authenticationTime: MINUTE / 2,
  unauthenticated: 64,
  framesPerMinute: 1200,
  setupCodeLength: 16,
} as const;

export function frame(type: number, body: Value): Uint8Array {
  return encode([type, body]);
}

/** Splits a frame into its type and its body. */
export function open(message: Uint8Array): { type: number; body: Fields } {
  const value = decode(message);
  if (!Array.isArray(value) || value.length !== 2 || typeof value[0] !== "number") throw new DecodeError("not a frame");
  return { type: value[0], body: new Fields(value[1]) };
}

/** The fields of a map or the items of an array. Each must be read, and nothing else may be there. */
export class Fields {
  readonly raw: Value;
  readonly #values: Map<number, Value>;

  constructor(raw: Value | undefined) {
    if (raw instanceof Map) this.#values = new Map(raw);
    else if (Array.isArray(raw)) this.#values = new Map(raw.entries());
    else throw new DecodeError("neither a map nor an array");
    this.raw = raw;
  }

  has(key: number): boolean {
    return this.#values.has(key);
  }

  uint(key: number, max: number = Number.MAX_SAFE_INTEGER): number {
    const value = this.#take(key);
    if (typeof value !== "number" || value > max) throw new DecodeError(`field ${key} is not a valid number`);
    return value;
  }

  bytes(key: number, length: number): Uint8Array {
    const value = this.data(key, length);
    if (value.length !== length) throw new DecodeError(`field ${key} has a wrong length`);
    return value;
  }

  data(key: number, max: number): Uint8Array {
    const value = this.#take(key);
    if (!(value instanceof Uint8Array) || value.length > max) throw new DecodeError(`field ${key} is not valid data`);
    return value;
  }

  text(key: number, max: number): string {
    const value = this.#take(key);
    if (typeof value !== "string" || value.length > max) throw new DecodeError(`field ${key} is not a valid text`);
    return value;
  }

  /** The author of an order: a device or the recovery key. */
  author(key: number): Uint8Array | "recovery" {
    if (this.#values.get(key) === "recovery") {
      this.#take(key);
      return "recovery";
    }
    return this.bytes(key, 16);
  }

  list<T>(key: number, max: number, read: (items: Fields, index: number) => T): T[] {
    const value = this.#take(key);
    if (!Array.isArray(value) || value.length > max) throw new DecodeError(`field ${key} is not a valid list`);
    const items = new Fields(value);
    const result = value.map((_, index) => read(items, index));
    items.end();
    return result;
  }

  fields(key: number): Fields {
    return new Fields(this.#take(key));
  }

  /** Checks that nothing unknown remains. */
  end(): void {
    if (this.#values.size > 0) throw new DecodeError("unknown fields");
  }

  #take(key: number): Value {
    const value = this.#values.get(key);
    if (value === undefined) throw new DecodeError(`field ${key} is missing`);
    this.#values.delete(key);
    return value;
  }
}
