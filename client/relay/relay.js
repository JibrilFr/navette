var __defProp = Object.defineProperty;
var __name = (target, value) => __defProp(target, "name", { value, configurable: true });

// src/cbor.ts
var DecodeError = class extends Error {
  static {
    __name(this, "DecodeError");
  }
};
var MAX_DEPTH = 8;
var [UINT, BYTES, TEXT, ARRAY, MAP, SIMPLE] = [0, 2, 3, 4, 5, 7];
var [FALSE, TRUE, NULL] = [20, 21, 22];
var Reader = class {
  static {
    __name(this, "Reader");
  }
  #bytes;
  #view;
  #at = 0;
  /** How many more values may come. */
  #room;
  constructor(bytes2, maxValues) {
    this.#bytes = bytes2;
    this.#room = maxValues;
    this.#view = new DataView(bytes2.buffer, bytes2.byteOffset, bytes2.byteLength);
  }
  get isAtEnd() {
    return this.#at === this.#bytes.length;
  }
  value(depth = 0) {
    if (depth > MAX_DEPTH) throw new DecodeError("too deep");
    const initial = this.#take(1)[0] ?? 0;
    const major = initial >> 5;
    const short = initial & 31;
    if (major === SIMPLE) {
      if (short === FALSE || short === TRUE) return short === TRUE;
      if (short === NULL) return null;
      throw new DecodeError("not allowed");
    }
    const argument = this.#argument(short);
    switch (major) {
      case UINT:
        return argument;
      case BYTES:
        return this.#take(argument);
      case TEXT:
        return this.#text(argument);
      case ARRAY: {
        this.#checkCount(argument, 1);
        return Array.from({ length: argument }, () => this.value(depth + 1));
      }
      case MAP:
        return this.#map(argument, depth);
      default:
        throw new DecodeError("not allowed");
    }
  }
  #map(length, depth) {
    this.#checkCount(length, 2);
    const map = /* @__PURE__ */ new Map();
    let previous = -1;
    for (let i = 0; i < length; i++) {
      const key = this.value(depth + 1);
      if (typeof key !== "number" || key <= previous) throw new DecodeError("wrong map key");
      previous = key;
      map.set(key, this.value(depth + 1));
    }
    return map;
  }
  #text(length) {
    try {
      return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(this.#take(length));
    } catch (error) {
      throw error instanceof DecodeError ? error : new DecodeError("not UTF-8");
    }
  }
  #argument(short) {
    if (short < 24) return short;
    if (short > 27) throw new DecodeError("not allowed");
    const size = 2 ** (short - 24);
    const at = this.#at;
    this.#take(size);
    const value = {
      1: () => this.#view.getUint8(at),
      2: () => this.#view.getUint16(at),
      4: () => this.#view.getUint32(at),
      8: () => Number(this.#view.getBigUint64(at))
    }[size]();
    if (value < (size === 1 ? 24 : 2 ** (4 * size))) throw new DecodeError("not the shortest form");
    if (!Number.isSafeInteger(value)) throw new DecodeError("too large");
    return value;
  }
  /** Every value takes at least one byte, and much more once in memory. */
  #checkCount(count, values) {
    if (count * values > this.#bytes.length - this.#at) throw new DecodeError("too short");
    this.#room -= count * values;
    if (this.#room < 0) throw new DecodeError("too many values");
  }
  #take(length) {
    if (length > this.#bytes.length - this.#at) throw new DecodeError("too short");
    this.#at += length;
    return this.#bytes.subarray(this.#at - length, this.#at);
  }
};
function decode(bytes2, maxValues = 16384) {
  const reader = new Reader(bytes2, maxValues);
  const value = reader.value();
  if (!reader.isAtEnd) throw new DecodeError("trailing bytes");
  return value;
}
__name(decode, "decode");
function encode(value) {
  const parts = [];
  write(value, parts);
  return concat(parts);
}
__name(encode, "encode");
function write(value, parts) {
  if (typeof value === "number") {
    parts.push(head(UINT, value));
  } else if (typeof value === "string") {
    const bytes2 = new TextEncoder().encode(value);
    parts.push(head(TEXT, bytes2.length), bytes2);
  } else if (typeof value === "boolean" || value === null) {
    parts.push(head(SIMPLE, value === null ? NULL : value ? TRUE : FALSE));
  } else if (value instanceof Uint8Array) {
    parts.push(head(BYTES, value.length), value);
  } else if (value instanceof Map) {
    parts.push(head(MAP, value.size));
    for (const [key, item] of [...value].sort(([a], [b]) => a - b)) {
      parts.push(head(UINT, key));
      write(item, parts);
    }
  } else {
    const items = value;
    parts.push(head(ARRAY, items.length));
    for (const item of items) write(item, parts);
  }
}
__name(write, "write");
function head(major, argument) {
  const size = argument < 24 ? 0 : argument < 2 ** 8 ? 1 : argument < 2 ** 16 ? 2 : argument < 2 ** 32 ? 4 : 8;
  const bytes2 = new Uint8Array(1 + size);
  bytes2[0] = major << 5 | (size === 0 ? argument : 24 + Math.log2(size));
  let rest = argument;
  for (let at = size; at > 0; at--) {
    bytes2[at] = rest % 256;
    rest = Math.floor(rest / 256);
  }
  return bytes2;
}
__name(head, "head");
function concat(parts) {
  const bytes2 = new Uint8Array(parts.reduce((length, part) => length + part.length, 0));
  let at = 0;
  for (const part of parts) {
    bytes2.set(part, at);
    at += part.length;
  }
  return bytes2;
}
__name(concat, "concat");

// src/frames.ts
var Frame = {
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
  connected: 28,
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
  recoveredEntries: 112
};
var Close = {
  done: 1e3,
  invalidFrame: 4e3,
  refused: 4001,
  tooSlow: 4002,
  replaced: 4003,
  revoked: 4004,
  tooMany: 4005,
  peerLeft: 4006,
  /** The relay itself failed, for example because the free plan is used up for today. */
  failed: 1011
};
var Refusal = { noRecipient: 0, full: 1, unknown: 2 };
var OrderRefusal = { wrongSequence: 0, tooManyDevices: 1 };
var MINUTE = 6e4;
var DAY = 24 * 60 * MINUTE;
var Limits = {
  /** Every part of a packet has this size, except the last one. */
  partSize: 2 ** 20,
  /** How many entries of the book go in one frame: a device refuses more than 8 192. */
  entriesPerFrame: 4096,
  /** The largest item, its padding and that of its packet. */
  parts: 128,
  /** What may wait for the whole network, in bytes: the free plan stores 1 GB. */
  waitingBytes: 640 * 2 ** 20,
  packetsPerDevice: 4e3,
  /** How long a packet may stay incomplete after its last part. */
  incompleteLifetime: 60 * MINUTE,
  recipients: 32,
  devices: 64,
  lifetime: 7 * DAY,
  /** How many packets are sent before the device confirms the first one. */
  window: 8,
  entrySize: 80 * 1024,
  entriesPerDevice: 4096,
  /** The stored book, sent and received in one go for a recovery. */
  bookBytesPerDevice: 4 * 2 ** 20,
  bookBytes: 12 * 2 ** 20,
  recoveredEntries: 8192,
  announcements: 9,
  announcementSize: 1024,
  /** Any frame but those that carry a part or a whole book. */
  frameSize: 2 ** 20 + 4096,
  recoverFrameSize: 2 ** 24,
  /** How many CBOR values a frame may hold: they take much more memory than bytes. */
  values: 16384,
  recoverValues: 32768,
  pairingFrameSize: 2 ** 16 + 256,
  pairingBytes: 2 ** 24,
  pairingMessages: 512,
  pairingLifetime: 2 * MINUTE,
  authenticationTime: MINUTE / 2,
  /** To send the whole book, and to choose the devices to keep after reading it. */
  recoveryTime: 2 * MINUTE,
  recoveryChoiceTime: 15 * MINUTE,
  /** Connections that are not authenticated, in all and from one address. The oldest makes room. */
  unauthenticated: { setup: 16, connect: 64, recover: 16, pair: 32 },
  unauthenticatedPerOrigin: { setup: 4, connect: 16, recover: 4, pair: 4 },
  framesPerMinute: 1200,
  setupCodeLength: 16,
  setupCodeMaxLength: 256
};
function frame(type, body) {
  return encode([type, body]);
}
__name(frame, "frame");
function open(message, values = Limits.values) {
  const value = decode(message, values);
  if (!Array.isArray(value) || value.length !== 2 || typeof value[0] !== "number") throw new DecodeError("not a frame");
  return { type: value[0], body: new Fields(value[1]) };
}
__name(open, "open");
var Fields = class _Fields {
  static {
    __name(this, "Fields");
  }
  raw;
  #values;
  constructor(raw) {
    if (raw instanceof Map) this.#values = new Map(raw);
    else if (Array.isArray(raw)) this.#values = new Map(raw.entries());
    else throw new DecodeError("neither a map nor an array");
    this.raw = raw;
  }
  has(key) {
    return this.#values.has(key);
  }
  uint(key, max = Number.MAX_SAFE_INTEGER) {
    const value = this.#take(key);
    if (typeof value !== "number" || value > max) throw new DecodeError(`field ${key} is not a valid number`);
    return value;
  }
  bytes(key, length) {
    const value = this.data(key, length);
    if (value.length !== length) throw new DecodeError(`field ${key} has a wrong length`);
    return value;
  }
  data(key, max) {
    const value = this.#take(key);
    if (!(value instanceof Uint8Array) || value.length > max) throw new DecodeError(`field ${key} is not valid data`);
    return value;
  }
  text(key, max) {
    const value = this.#take(key);
    if (typeof value !== "string" || value.length > max) throw new DecodeError(`field ${key} is not a valid text`);
    return value;
  }
  /** The author of an order: a device or the recovery key. */
  author(key) {
    if (this.#values.get(key) === "recovery") {
      this.#take(key);
      return "recovery";
    }
    return this.bytes(key, 16);
  }
  list(key, max, read) {
    const value = this.#take(key);
    if (!Array.isArray(value) || value.length > max) throw new DecodeError(`field ${key} is not a valid list`);
    const items = new _Fields(value);
    const result = value.map((_, index) => read(items, index));
    items.end();
    return result;
  }
  fields(key) {
    return new _Fields(this.#take(key));
  }
  /** Checks that nothing unknown remains. */
  end() {
    if (this.#values.size > 0) throw new DecodeError("unknown fields");
  }
  #take(key) {
    const value = this.#values.get(key);
    if (value === void 0) throw new DecodeError(`field ${key} is missing`);
    this.#values.delete(key);
    return value;
  }
};

// src/crypto.ts
function label(name) {
  return new TextEncoder().encode(`navette/v1/${name}\0`);
}
__name(label, "label");
async function hash(...parts) {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", concat(parts)));
}
__name(hash, "hash");
async function deviceId(identity) {
  return (await hash(label("device-id"), identity)).slice(0, 16);
}
__name(deviceId, "deviceId");
function relayId(host) {
  return hash(label("relay-id"), new TextEncoder().encode(`https://${host}`));
}
__name(relayId, "relayId");
async function isSameSecret(a, b) {
  const [first, second] = await Promise.all([a, b].map((text) => hash(new TextEncoder().encode(text))));
  return first !== void 0 && second !== void 0 && crypto.subtle.timingSafeEqual(first, second);
}
__name(isSameSecret, "isSameSecret");
async function verify(publicKey, context, data, signature) {
  try {
    const key = await crypto.subtle.importKey("raw", publicKey, "Ed25519", false, ["verify"]);
    return await crypto.subtle.verify("Ed25519", key, signature, concat([label(context), encode(data)]));
  } catch {
    return false;
  }
}
__name(verify, "verify");
function isEqual(a, b) {
  return a.length === b.length && a.every((byte, at) => byte === b[at]);
}
__name(isEqual, "isEqual");
function toHex(bytes2) {
  return Array.from(bytes2, (byte) => byte.toString(16).padStart(2, "0")).join("");
}
__name(toHex, "toHex");

// src/store.ts
var SCHEMA = `
  CREATE TABLE IF NOT EXISTS claim (
    id INTEGER PRIMARY KEY CHECK (id = 0), network_id BLOB, recovery_key BLOB, generation INTEGER, sequence INTEGER,
    setup_code BLOB
  );
  CREATE TABLE IF NOT EXISTS device (id BLOB PRIMARY KEY, key BLOB, announcements BLOB) WITHOUT ROWID;
  CREATE TABLE IF NOT EXISTS packet (
    id INTEGER PRIMARY KEY AUTOINCREMENT, sender BLOB, packet_id BLOB, created_at INTEGER, expires_at INTEGER,
    keep_until INTEGER, parts INTEGER, stored INTEGER, size INTEGER, waiting INTEGER, UNIQUE (sender, packet_id)
  );
  CREATE TABLE IF NOT EXISTS part (id INTEGER PRIMARY KEY, bytes BLOB);
  CREATE TABLE IF NOT EXISTS delivery (recipient BLOB, packet INTEGER, PRIMARY KEY (recipient, packet)) WITHOUT ROWID;
  CREATE INDEX IF NOT EXISTS delivery_packet ON delivery (packet);
  CREATE TABLE IF NOT EXISTS entry (id BLOB, author BLOB, bytes BLOB, PRIMARY KEY (author, id));
`;
var partRow = /* @__PURE__ */ __name((packet, index) => packet * Limits.parts + index, "partRow");
var Store = class {
  static {
    __name(this, "Store");
  }
  #storage;
  constructor(storage) {
    this.#storage = storage;
    storage.sql.exec(SCHEMA);
  }
  // --- The network ---
  claim() {
    const row = this.#first("SELECT * FROM claim");
    if (!row) return void 0;
    return {
      networkId: bytes(row.network_id),
      recoveryKey: bytes(row.recovery_key),
      generation: Number(row.generation),
      sequence: Number(row.sequence),
      setupCode: bytes(row.setup_code)
    };
  }
  /** Forgets everything, then belongs to a new network. */
  start(claim, device, key) {
    this.#storage.transactionSync(() => {
      for (const table of ["claim", "device", "packet", "part", "delivery", "entry"]) this.#run(`DELETE FROM ${table}`);
      this.#run(
        "INSERT INTO claim VALUES (0, ?, ?, ?, ?, ?)",
        ...[claim.networkId, claim.recoveryKey, claim.generation, claim.sequence, claim.setupCode]
      );
      this.#run("INSERT INTO device VALUES (?, ?, NULL)", device, key);
    });
  }
  /** §12.3: the recovery key replaces everything but the network itself. Returns the new order sequence. */
  recover(key, generation, devices, entries) {
    return this.#storage.transactionSync(() => {
      for (const table of ["device", "packet", "part", "delivery", "entry"]) this.#run(`DELETE FROM ${table}`);
      this.#run("UPDATE claim SET recovery_key = ?, generation = ?, sequence = sequence + 1", key, generation);
      for (const [id, identity] of devices)
        this.#run("INSERT OR REPLACE INTO device VALUES (?, ?, NULL)", id, identity);
      for (const [id, entry] of entries) this.#putEntry(new Uint8Array(), id, entry);
      return Number(this.#first("SELECT sequence FROM claim")?.sequence);
    });
  }
  // --- The allow list ---
  deviceKey(device) {
    const row = this.#first("SELECT key FROM device WHERE id = ?", device);
    return row && bytes(row.key);
  }
  deviceCount() {
    return this.#count("SELECT COUNT(*) AS n FROM device");
  }
  allow(device, key) {
    this.#run("INSERT INTO device VALUES (?, ?, NULL) ON CONFLICT DO UPDATE SET key = excluded.key", device, key);
  }
  /** Forgets a device, what was waiting for it, and its unfinished packets. The entries it stored may still be needed by the others. */
  revoke(device) {
    this.#run("DELETE FROM device WHERE id = ?", device);
    const waiting = this.#all("SELECT packet FROM delivery WHERE recipient = ?", device);
    for (const { packet } of waiting) this.#deliver(device, Number(packet));
    const unfinished = this.#all("SELECT id FROM packet WHERE sender = ? AND stored < parts", device);
    for (const { id } of unfinished) this.#deletePacket(Number(id));
  }
  nextSequence() {
    this.#run("UPDATE claim SET sequence = sequence + 1");
    return this.claim()?.sequence ?? 0;
  }
  // --- Packets ---
  /** Stores a part. Returns how many parts are stored now, or why the packet is refused. */
  putPart(packet, now) {
    return this.#storage.transactionSync(() => {
      const known = this.#packet(packet.sender, packet.packetId);
      const started = known ? { ...known, skipped: [] } : this.#startPacket(packet, now);
      if (typeof started === "number") return { refusal: started };
      const { id, parts, stored, skipped, expiresAt } = started;
      if (packet.index !== stored || packet.count !== parts) return { stored, skipped, expiresAt };
      const used = this.#count("SELECT COALESCE(SUM(size), 0) AS n FROM packet");
      if (used + packet.bytes.length > Limits.waitingBytes) {
        this.#deletePacket(id);
        return { refusal: Refusal.full };
      }
      this.#run("INSERT INTO part VALUES (?, ?)", partRow(id, stored), packet.bytes);
      const row = this.#first(
        `UPDATE packet SET stored = stored + 1, size = size + ?,
         expires_at = CASE WHEN stored + 1 = parts THEN keep_until ELSE MIN(keep_until, ?) END
         WHERE id = ? RETURNING expires_at`,
        ...[packet.bytes.length, now + Limits.incompleteLifetime, id]
      );
      return { stored: stored + 1, skipped, expiresAt: Number(row?.expires_at) };
    });
  }
  #startPacket({ sender, packetId, count, start }, now) {
    if (!start) return Refusal.unknown;
    const allowed = start.recipients.filter((device) => this.deviceKey(device));
    if (allowed.length === 0) return Refusal.noRecipient;
    const recipients = allowed.filter(
      (device) => this.#count("SELECT COUNT(*) AS n FROM delivery WHERE recipient = ?", device) < Limits.packetsPerDevice
    );
    if (recipients.length === 0) return Refusal.full;
    const keepUntil = now + start.lifetime;
    const id = Number(
      this.#first(
        "INSERT INTO packet VALUES (NULL, ?, ?, ?, ?, ?, ?, 0, 0, ?) RETURNING id",
        ...[sender, packetId, now - start.age, keepUntil, keepUntil, count, recipients.length]
      )?.id
    );
    for (const device of recipients) this.#run("INSERT INTO delivery VALUES (?, ?)", device, id);
    const skipped = start.recipients.filter((device) => !recipients.includes(device));
    return { id, parts: count, stored: 0, skipped, expiresAt: keepUntil };
  }
  recipients(sender, packetId) {
    const packet = this.#packet(sender, packetId);
    if (!packet) return [];
    return this.#all("SELECT recipient FROM delivery WHERE packet = ?", packet.id).map((row) => bytes(row.recipient));
  }
  /** The next complete packets for a device, oldest first, except those already sent. */
  waiting(device, sent, now) {
    return this.#all(
      `SELECT id FROM delivery JOIN packet ON id = packet
       WHERE recipient = ? AND stored = parts AND expires_at > ? ORDER BY id LIMIT ?`,
      ...[device, now, Limits.window]
    ).map((row) => Number(row.id)).filter((id) => !sent.includes(id));
  }
  /** The number of a packet that waits for this device. */
  waitingPacket(device, sender, packetId) {
    const id = this.#packet(sender, packetId)?.id;
    if (id === void 0) return void 0;
    return this.isWaiting(device, id) ? id : void 0;
  }
  isWaiting(device, packet) {
    return this.#first("SELECT 1 FROM delivery WHERE recipient = ? AND packet = ?", device, packet) !== void 0;
  }
  part(packet, index, now) {
    const row = this.#first(
      "SELECT sender, packet_id, parts, created_at, bytes FROM packet, part WHERE packet.id = ? AND part.id = ?",
      ...[packet, partRow(packet, index)]
    );
    if (!row) return void 0;
    return {
      sender: bytes(row.sender),
      packetId: bytes(row.packet_id),
      index,
      count: Number(row.parts),
      bytes: bytes(row.bytes),
      age: Math.max(0, now - Number(row.created_at))
    };
  }
  delivered(device, packet) {
    this.#storage.transactionSync(() => this.#deliver(device, packet));
  }
  /** Returns the devices that were waiting for the packet. */
  withdraw(sender, packetId) {
    const recipients = this.recipients(sender, packetId);
    const packet = this.#packet(sender, packetId);
    if (packet) this.#storage.transactionSync(() => this.#deletePacket(packet.id));
    return recipients;
  }
  /** Deletes what is too old. Returns when to come back, and the devices that were waiting for it. */
  expire(now) {
    const query = "SELECT DISTINCT recipient FROM delivery JOIN packet ON id = packet WHERE expires_at <= ?";
    const recipients = this.#all(query, now).map((row) => bytes(row.recipient));
    for (const { id } of this.#all("SELECT id FROM packet WHERE expires_at <= ?", now)) this.#deletePacket(Number(id));
    const next = this.#first("SELECT MIN(expires_at) AS next FROM packet")?.next;
    return { next: typeof next === "number" ? next : void 0, recipients };
  }
  // --- The book and the receive keys ---
  /** Stores entries of the device book, up to the limits. Returns how many are stored. */
  putEntries(author, entries) {
    return this.#storage.transactionSync(() => {
      let room = Limits.entriesPerDevice - this.#count("SELECT COUNT(*) AS n FROM entry WHERE author = ?", author);
      const size = "SELECT COALESCE(SUM(LENGTH(bytes)), 0) AS n FROM entry";
      let bytesLeft = Math.min(
        Limits.bookBytes - this.#count(size),
        Limits.bookBytesPerDevice - this.#count(`${size} WHERE author = ?`, author)
      );
      let stored = 0;
      for (const [id, entry] of entries) {
        const known = this.#first("SELECT LENGTH(bytes) AS size FROM entry WHERE author = ? AND id = ?", author, id);
        bytesLeft -= entry.length - Number(known?.size ?? 0);
        if (bytesLeft < 0 || !known && room-- <= 0) break;
        this.#putEntry(author, id, entry);
        stored++;
      }
      return stored;
    });
  }
  *entries() {
    for (const row of this.#storage.sql.exec("SELECT id, bytes FROM entry ORDER BY rowid")) {
      yield [bytes(row.id), bytes(row.bytes)];
    }
  }
  putAnnouncements(device, announcements) {
    this.#run("UPDATE device SET announcements = ? WHERE id = ?", announcements, device);
  }
  announcements() {
    const rows = this.#all("SELECT id, announcements FROM device WHERE announcements IS NOT NULL ORDER BY id");
    return rows.map((row) => [bytes(row.id), bytes(row.announcements)]);
  }
  // --- Inside ---
  #packet(sender, packetId) {
    const row = this.#first("SELECT * FROM packet WHERE sender = ? AND packet_id = ?", sender, packetId);
    return row && {
      id: Number(row.id),
      parts: Number(row.parts),
      stored: Number(row.stored),
      expiresAt: Number(row.expires_at)
    };
  }
  #deliver(device, packet) {
    const { rowsWritten } = this.#run("DELETE FROM delivery WHERE recipient = ? AND packet = ?", device, packet);
    if (rowsWritten === 0) return;
    const left = this.#first("UPDATE packet SET waiting = waiting - 1 WHERE id = ? RETURNING waiting", packet)?.waiting;
    if (left === 0) this.#deletePacket(packet);
  }
  #deletePacket(packet) {
    this.#run("DELETE FROM delivery WHERE packet = ?", packet);
    this.#run("DELETE FROM part WHERE id >= ? AND id < ?", partRow(packet, 0), partRow(packet + 1, 0));
    this.#run("DELETE FROM packet WHERE id = ?", packet);
  }
  #putEntry(author, id, entry) {
    this.#run(
      "INSERT INTO entry VALUES (?, ?, ?) ON CONFLICT DO UPDATE SET bytes = excluded.bytes",
      ...[id, author, entry]
    );
  }
  #run(query, ...values) {
    const owned = values.map((value) => typeof value === "number" ? value : value.slice().buffer);
    return this.#storage.sql.exec(query, ...owned);
  }
  #all(query, ...values) {
    return this.#run(query, ...values).toArray();
  }
  #first(query, ...values) {
    return this.#all(query, ...values)[0];
  }
  #count(query, ...values) {
    return Number(this.#first(query, ...values)?.n);
  }
};
function bytes(value) {
  if (!(value instanceof ArrayBuffer)) throw new Error("the database holds an unexpected value");
  return new Uint8Array(value);
}
__name(bytes, "bytes");
function hasDuplicates(ids) {
  return new Set(ids.map(toHex)).size !== ids.length;
}
__name(hasDuplicates, "hasDuplicates");

// src/connection.ts
var ROLES = ["setup", "connect", "recover", "pair"];
function isRole(text) {
  return ROLES.includes(text);
}
__name(isRole, "isRole");
function connection(socket) {
  return socket.deserializeAttachment();
}
__name(connection, "connection");
function update(socket, changes) {
  socket.serializeAttachment({ ...connection(socket), ...changes });
}
__name(update, "update");
function lifetime({ role, hasRead }) {
  if (role === "recover") return hasRead ? Limits.recoveryChoiceTime : Limits.recoveryTime;
  return role === "pair" ? Limits.pairingLifetime : Limits.authenticationTime;
}
__name(lifetime, "lifetime");
function send(socket, message) {
  if (socket.readyState === WebSocket.OPEN) socket.send(message);
}
__name(send, "send");
function network(address) {
  if (!address.includes(":")) return address;
  const [before = "", after] = address.toLowerCase().split("::");
  const split = /* @__PURE__ */ __name((text) => text === "" ? [] : text.split(":"), "split");
  const [start, end] = [split(before), split(after ?? "")];
  const zeros = after === void 0 ? 0 : 8 - start.length - end.length;
  const groups = [...start, ...Array.from({ length: Math.max(0, zeros) }, () => "0"), ...end];
  return groups.slice(0, 4).map((group) => Number.parseInt(group, 16).toString(16)).join(":");
}
__name(network, "network");
function readEntry(items, at) {
  const pair = items.fields(at);
  const entry = [pair.bytes(0, 32), pair.data(1, Limits.entrySize)];
  pair.end();
  return entry;
}
__name(readEntry, "readEntry");
function readPacket(sender, body) {
  const index = body.uint(3, Limits.parts - 1);
  const count = body.uint(4, Limits.parts);
  const bytes2 = body.data(5, Limits.partSize);
  const isLast = index === count - 1;
  if (index >= count || !isLast && bytes2.length !== Limits.partSize || bytes2.length === 0) {
    throw new DecodeError("wrong part");
  }
  const packet = { sender, packetId: body.bytes(2, 16), index, count, bytes: bytes2 };
  if (index === 0) {
    const recipients = body.list(1, Limits.recipients, (items, at) => items.bytes(at, 16));
    if (recipients.length === 0 || hasDuplicates(recipients)) throw new DecodeError("wrong recipients");
    packet.start = { recipients, age: body.uint(6, Limits.lifetime), lifetime: body.uint(7, Limits.lifetime) };
  }
  body.end();
  return packet;
}
__name(readPacket, "readPacket");

// src/version.ts
var PROTOCOL_VERSION = 1;
var RELAY_VERSION = 1;
var HEALTH_PATH = "/v1/health";

// src/relay.ts
import { DurableObject } from "cloudflare:workers";
var Rejection = class extends Error {
  static {
    __name(this, "Rejection");
  }
  code;
  constructor(code) {
    super();
    this.code = code;
  }
};
var Relay = class extends DurableObject {
  static {
    __name(this, "Relay");
  }
  #store;
  /** Frames received this minute, by device. Losing it when the object leaves the memory does not matter. */
  #activity = /* @__PURE__ */ new Map();
  /** The end of what each connection asked and that is not finished yet. */
  #queues = /* @__PURE__ */ new WeakMap();
  /** The connection of each authenticated device. */
  #online = /* @__PURE__ */ new Map();
  constructor(ctx, env) {
    super(ctx, env);
    this.#store = new Store(ctx.storage);
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
    for (const socket of ctx.getWebSockets()) {
      const { device } = connection(socket);
      if (device && socket.readyState === WebSocket.OPEN) this.#online.set(toHex(device), socket);
    }
  }
  async fetch(request) {
    const url = new URL(request.url);
    const role = url.pathname.replace("/v1/", "");
    if (!isRole(role)) return new Response(null, { status: 404 });
    if (role !== "setup" && !this.#store.claim()) return new Response(null, { status: 409 });
    const relay = await relayId(url.host);
    const origin = network(request.headers.get("CF-Connecting-IP") ?? "");
    this.#makeRoom(role, origin);
    const { 0: client, 1: server } = new WebSocketPair();
    const nonce = crypto.getRandomValues(new Uint8Array(32));
    const counters = { sent: [], isCaughtUp: false, messages: 0, received: 0 };
    this.ctx.acceptWebSocket(server, [role]);
    server.serializeAttachment({ role, relay, origin, openedAt: Date.now(), nonce, ...counters });
    if (role !== "pair") {
      const challenge = /* @__PURE__ */ new Map([[1, nonce]]);
      const claim = role === "recover" && this.#store.claim();
      if (claim) challenge.set(2, claim.sequence).set(3, claim.generation).set(4, claim.networkId);
      server.send(frame(Frame.challenge, challenge));
    }
    return new Response(null, { status: 101, webSocket: client });
  }
  /**
   * Closes the connections that did not authenticate in time, then the oldest ones if there are too many: refusing the
   * new one instead would let a stranger lock the devices out.
   */
  #makeRoom(role, origin) {
    const waiting = [];
    for (const socket of this.ctx.getWebSockets(role)) {
      const state = connection(socket);
      if (state.device || state.isClosed || socket.readyState !== WebSocket.OPEN) continue;
      if (Date.now() - state.openedAt > lifetime(state)) this.#close(socket, Close.tooSlow);
      else waiting.push({ socket, state });
    }
    waiting.sort((a, b) => a.state.openedAt - b.state.openedAt);
    const sameOrigin = waiting.filter(({ state }) => state.origin === origin);
    const isOriginFull = sameOrigin.length >= Limits.unauthenticatedPerOrigin[role];
    const oldest = isOriginFull ? sameOrigin[0] : waiting.length >= Limits.unauthenticated[role] ? waiting[0] : void 0;
    if (oldest) this.#close(oldest.socket, Close.tooMany);
  }
  async webSocketMessage(socket, message) {
    const previous = this.#queues.get(socket);
    if (previous && !connection(socket).device) return this.#close(socket, Close.invalidFrame);
    const current = (previous ?? Promise.resolve()).then(() => this.#treat(socket, message));
    this.#queues.set(socket, current);
    await current;
    if (this.#queues.get(socket) === current) this.#queues.delete(socket);
  }
  async #treat(socket, message) {
    if (connection(socket).isClosed) return;
    try {
      if (typeof message === "string") throw new Rejection(Close.invalidFrame);
      await this.#receive(socket, new Uint8Array(message));
    } catch (error) {
      if (error instanceof Rejection) this.#close(socket, error.code);
      else this.#close(socket, error instanceof DecodeError ? Close.invalidFrame : Close.failed);
    }
  }
  async #receive(socket, message) {
    const state = connection(socket);
    if (state.device) return this.#receiveFromDevice(socket, state, state.device, message);
    if (Date.now() - state.openedAt > lifetime(state)) throw new Rejection(Close.tooSlow);
    if (state.role === "pair") return this.#relayPairing(socket, state, message);
    const isRecovery = state.role === "recover";
    if (message.length > (isRecovery ? Limits.recoverFrameSize : 2048)) throw new Rejection(Close.invalidFrame);
    const { type, body } = open(message, isRecovery ? Limits.recoverValues : void 0);
    if (state.role === "connect" && type === Frame.authenticate) return this.#authenticate(socket, state, body);
    if (state.role === "setup" && type === Frame.setup) return this.#setUp(socket, state, body);
    if (isRecovery && type === Frame.recoverRead) return this.#readBook(socket, state, body);
    if (isRecovery && type === Frame.recover) return this.#recover(socket, state, body);
    throw new Rejection(Close.invalidFrame);
  }
  // --- §8.2: setup ---
  async #setUp(socket, { relay, nonce }, body) {
    const code = body.text(1, 256);
    const networkId = body.bytes(2, 16);
    const recoveryKey = body.bytes(3, 32);
    const generation = body.uint(4);
    const device = body.bytes(5, 16);
    const key = body.bytes(6, 32);
    const signature = body.bytes(7, 64);
    body.end();
    const signed = [relay, nonce, networkId, recoveryKey, generation, device];
    const isValid = await isSameSecret(code, this.env.SETUP_CODE) && isEqual(await deviceId(key), device) && await verify(key, "relay-setup", signed, signature);
    const setupCode = await hash(label("setup-code"), new TextEncoder().encode(code));
    if (!isValid) throw new Rejection(Close.refused);
    const claim = this.#store.claim();
    if (claim && isEqual(claim.setupCode, setupCode)) {
      const isSame = isEqual(claim.networkId, networkId) && isEqual(claim.recoveryKey, recoveryKey) && claim.sequence === 0 && this.#store.deviceKey(device);
      if (!isSame) throw new Rejection(Close.refused);
    } else {
      for (const other of this.ctx.getWebSockets()) if (other !== socket) this.#close(other, Close.revoked);
      this.#store.start({ networkId, recoveryKey, generation, sequence: 0, setupCode }, device, key);
    }
    send(socket, frame(Frame.welcome, /* @__PURE__ */ new Map()));
    this.#close(socket, Close.done);
  }
  // --- §8.3: authentication ---
  async #authenticate(socket, state, body) {
    const device = body.bytes(1, 16);
    const clientNonce = body.bytes(2, 32);
    const signature = body.bytes(3, 64);
    body.end();
    const signed = [state.relay, state.nonce, clientNonce, device];
    const key = this.#store.deviceKey(device);
    if (!key || !await verify(key, "relay-auth", signed, signature)) throw new Rejection(Close.refused);
    const claim = this.#store.claim();
    const current = this.#store.deviceKey(device);
    if (!claim || !current || !isEqual(current, key)) throw new Rejection(Close.refused);
    if (connection(socket).isClosed || socket.readyState !== WebSocket.OPEN) return;
    const previous = this.#online.get(toHex(device));
    update(socket, { device, origin: "" });
    this.#online.set(toHex(device), socket);
    if (previous) this.#close(previous, Close.replaced);
    send(
      socket,
      frame(
        Frame.welcome,
        /* @__PURE__ */ new Map([
          [1, claim.sequence],
          [2, claim.generation]
        ])
      )
    );
    this.#sendWaiting(device);
    this.#tellConnected(previous ? [socket] : this.#online.values());
  }
  /** Tells devices which other ones are connected. */
  #tellConnected(sockets) {
    const connected = [...this.#online].map(([id, socket]) => ({ id, device: connection(socket).device }));
    for (const socket of sockets) {
      const own = toHex(connection(socket).device ?? new Uint8Array());
      const others = connected.flatMap(({ id, device }) => device && id !== own ? [device] : []);
      send(socket, frame(Frame.connected, /* @__PURE__ */ new Map([[1, others]])));
    }
  }
  // --- What an authenticated device sends ---
  async #receiveFromDevice(socket, state, device, message) {
    if (!this.#store.deviceKey(device)) throw new Rejection(Close.revoked);
    this.#countFrame(device);
    if (message.length > Limits.frameSize) throw new Rejection(Close.invalidFrame);
    const { type, body } = open(message);
    switch (type) {
      case Frame.order:
        return this.#applyOrder(socket, state.relay, body);
      case Frame.send:
        return this.#storePart(socket, device, body);
      case Frame.delivered: {
        const packet = this.#waitingPacket(device, body);
        body.end();
        if (packet !== void 0) {
          this.#store.delivered(device, packet);
          update(socket, { sent: state.sent.filter((id) => id !== packet) });
        }
        return this.#sendWaiting(device);
      }
      case Frame.requestPart: {
        const packet = this.#waitingPacket(device, body);
        const index = body.uint(3, Limits.parts - 1);
        body.end();
        if (packet !== void 0 && state.sent.includes(packet)) this.#sendPart(socket, packet, index);
        return;
      }
      case Frame.withdraw: {
        const packetId = body.bytes(1, 16);
        body.end();
        for (const recipient of this.#store.withdraw(device, packetId)) this.#sendWaiting(recipient);
        return;
      }
      case Frame.storeEntries: {
        const entries = body.list(1, Limits.entriesPerDevice, readEntry);
        body.end();
        const stored = this.#store.putEntries(device, entries);
        send(socket, frame(Frame.entriesStored, /* @__PURE__ */ new Map([[1, stored]])));
        return;
      }
      case Frame.fetchEntries:
        body.end();
        return this.#sendEntries(socket, Frame.entries);
      case Frame.storeAnnouncements: {
        const list = body.list(1, Limits.announcements, (items, at) => items.data(at, Limits.announcementSize));
        body.end();
        return this.#store.putAnnouncements(device, encode(list));
      }
      case Frame.fetchAnnouncements: {
        body.end();
        send(socket, frame(Frame.announcements, /* @__PURE__ */ new Map([[1, this.#store.announcements()]])));
        return;
      }
      default:
        throw new Rejection(Close.invalidFrame);
    }
  }
  #countFrame(device) {
    const id = toHex(device);
    const minute = Math.floor(Date.now() / 6e4);
    const previous = this.#activity.get(id);
    const frames = previous?.minute === minute ? previous.frames + 1 : 1;
    this.#activity.set(id, { minute, frames });
    if (frames > Limits.framesPerMinute) throw new Rejection(Close.tooMany);
  }
  // --- §8.4: the allow list ---
  async #applyOrder(socket, relay, body) {
    const order = body.fields(0);
    const signature = body.bytes(1, 64);
    body.end();
    const networkId = order.bytes(1, 16);
    const sequence = order.uint(2);
    const isAllow = order.uint(3, 1) === 0;
    const target = order.bytes(4, 16);
    const key = isAllow ? order.bytes(5, 32) : void 0;
    const author = order.author(6);
    order.end();
    if (key && !isEqual(await deviceId(key), target)) throw new Rejection(Close.invalidFrame);
    const authorKey = /* @__PURE__ */ __name(() => author === "recovery" ? this.#store.claim()?.recoveryKey : this.#store.deviceKey(author), "authorKey");
    const verified = authorKey();
    const signed = [relay, order.raw];
    if (!verified || !await verify(verified, "relay-order", signed, signature)) throw new Rejection(Close.refused);
    const claim = this.#store.claim();
    const current = authorKey();
    if (!claim || !current || !isEqual(current, verified) || !isEqual(claim.networkId, networkId)) {
      throw new Rejection(Close.refused);
    }
    const isTooMany = key && !this.#store.deviceKey(target) && this.#store.deviceCount() >= Limits.devices;
    if (sequence !== claim.sequence + 1 || isTooMany) {
      const reason = isTooMany ? OrderRefusal.tooManyDevices : OrderRefusal.wrongSequence;
      const fields = [claim.sequence, sequence !== claim.sequence + 1 ? OrderRefusal.wrongSequence : reason];
      send(socket, frame(Frame.orderRefused, new Map(fields.map((value, at) => [at + 1, value]))));
      return;
    }
    if (isAllow === (this.#store.deviceKey(target) !== void 0)) {
      send(socket, frame(Frame.orderAccepted, /* @__PURE__ */ new Map([[1, claim.sequence]])));
      return;
    }
    if (key) this.#store.allow(target, key);
    else this.#store.revoke(target);
    const accepted = this.#store.nextSequence();
    const revoked = isAllow ? void 0 : this.#online.get(toHex(target));
    if (revoked && revoked !== socket) this.#close(revoked, Close.revoked);
    send(socket, frame(Frame.orderAccepted, /* @__PURE__ */ new Map([[1, accepted]])));
    if (revoked === socket) this.#close(socket, Close.revoked);
  }
  // --- §8.5: packets ---
  async #storePart(socket, sender, body) {
    const packet = readPacket(sender, body);
    const { packetId, count } = packet;
    const result = this.#store.putPart(packet, Date.now());
    if ("refusal" in result) {
      send(
        socket,
        frame(
          Frame.refused,
          /* @__PURE__ */ new Map([
            [1, packetId],
            [2, result.refusal]
          ])
        )
      );
      return;
    }
    const { stored, skipped, expiresAt } = result;
    const answer = /* @__PURE__ */ new Map([
      [1, packetId],
      [2, stored]
    ]);
    if (skipped.length > 0) answer.set(3, skipped);
    send(socket, frame(Frame.stored, answer));
    if (packet.index === 0) {
      const alarm = await this.ctx.storage.getAlarm();
      if (alarm === null || alarm > expiresAt) await this.ctx.storage.setAlarm(expiresAt);
    }
    if (stored === count) for (const device of this.#store.recipients(sender, packetId)) this.#sendWaiting(device);
  }
  /** Sends the first part of the next packets to a device, if it is connected. It asks for the other parts. */
  #sendWaiting(device) {
    const socket = this.#online.get(toHex(device));
    if (!socket) return;
    const state = connection(socket);
    const sent = state.sent.filter((packet) => this.#store.isWaiting(device, packet));
    const next = this.#store.waiting(device, sent, Date.now()).slice(0, Limits.window - sent.length);
    const isCaughtUp = state.isCaughtUp || sent.length + next.length < Limits.window;
    update(socket, { sent: [...sent, ...next], isCaughtUp });
    for (const packet of next) this.#sendPart(socket, packet, 0);
    if (isCaughtUp && !state.isCaughtUp) send(socket, frame(Frame.caughtUp, /* @__PURE__ */ new Map()));
  }
  #sendPart(socket, packet, index) {
    const part = this.#store.part(packet, index, Date.now());
    if (!part) return;
    const fields = [part.sender, part.packetId, part.index, part.count, part.bytes, part.age];
    send(socket, frame(Frame.receive, new Map(fields.map((value, at) => [at + 1, value]))));
  }
  #waitingPacket(device, body) {
    return this.#store.waitingPacket(device, body.bytes(1, 16), body.bytes(2, 16));
  }
  async alarm() {
    const now = Date.now();
    const { next, recipients } = this.#store.expire(now);
    if (next !== void 0) await this.ctx.storage.setAlarm(Math.max(next, now + 6e5));
    for (const recipient of recipients) this.#sendWaiting(recipient);
  }
  /** Sends every stored entry, in as many frames as needed. */
  #sendEntries(socket, type) {
    let batch = [];
    let size = 0;
    const flush = /* @__PURE__ */ __name((isLast) => {
      send(
        socket,
        frame(
          type,
          /* @__PURE__ */ new Map([
            [1, batch],
            [2, isLast ? 1 : 0]
          ])
        )
      );
      batch = [];
      size = 0;
    }, "flush");
    for (const entry of this.#store.entries()) {
      if (size + entry[1].length > Limits.partSize || batch.length >= Limits.entriesPerFrame) flush(false);
      batch.push(entry);
      size += entry[1].length + 64;
    }
    flush(true);
  }
  // --- §12.3: recovery ---
  async #readBook(socket, { relay, nonce }, body) {
    const signature = body.bytes(1, 64);
    body.end();
    const claim = this.#store.claim();
    if (!claim) throw new Rejection(Close.refused);
    const signed = [relay, nonce, claim.networkId];
    if (!await verify(claim.recoveryKey, "relay-recover-read", signed, signature)) {
      throw new Rejection(Close.refused);
    }
    update(socket, { hasRead: true });
    this.#sendEntries(socket, Frame.recoveredEntries);
  }
  async #recover(socket, { relay, nonce }, body) {
    const generation = body.uint(1);
    const key = body.bytes(2, 32);
    const devices = body.list(3, Limits.devices, (items, at) => {
      const device = items.fields(at);
      const entry = [device.bytes(0, 16), device.bytes(1, 32)];
      device.end();
      return entry;
    });
    const entries = body.list(4, Limits.recoveredEntries, readEntry);
    const signature = body.bytes(5, 64);
    body.end();
    const ids = await Promise.all(devices.map(([, identity]) => deviceId(identity)));
    const isConsistent = devices.every(([id], at) => isEqual(id, ids[at] ?? new Uint8Array()));
    if (!isConsistent || hasDuplicates(ids)) throw new Rejection(Close.invalidFrame);
    const before = this.#store.claim();
    if (!before) throw new Rejection(Close.refused);
    const book = await hash(label("relay-book"), encode(entries));
    const signed = [relay, nonce, before.networkId, generation, key, devices, book];
    const isSameKey = generation === before.generation && isEqual(key, before.recoveryKey);
    const isNextKey = generation === before.generation + 1;
    const isValid = await verify(before.recoveryKey, "relay-recover", signed, signature);
    const now = this.#store.claim();
    const isCurrent = now?.generation === before.generation && isEqual(now.recoveryKey, before.recoveryKey) && isEqual(now.networkId, before.networkId);
    if (!isValid || !isCurrent || !(isSameKey || isNextKey)) throw new Rejection(Close.refused);
    for (const other of this.ctx.getWebSockets()) if (other !== socket) this.#close(other, Close.revoked);
    const sequence = this.#store.recover(key, generation, devices, entries);
    send(socket, frame(Frame.welcome, /* @__PURE__ */ new Map([[1, sequence]])));
    this.#close(socket, Close.done);
  }
  // --- §9.2: pairing ---
  /** Passes messages between the two connections that gave the same meeting point. */
  #relayPairing(socket, state, message) {
    if (message.length > Limits.pairingFrameSize) throw new Rejection(Close.invalidFrame);
    const received = state.received + message.length;
    const messages = state.messages + 1;
    if (received > Limits.pairingBytes || messages > Limits.pairingMessages) throw new Rejection(Close.tooMany);
    const { type, body } = open(message);
    const rendezvous = body.bytes(1, 16);
    const data = body.data(2, Limits.pairingFrameSize);
    body.end();
    const isExpected = !state.rendezvous || isEqual(state.rendezvous, rendezvous);
    if (type !== Frame.pairing || !isExpected) throw new Rejection(Close.invalidFrame);
    const others = this.#pairingPeers(socket, rendezvous);
    if (others.length > 1) throw new Rejection(Close.refused);
    if (data.length === 0 && messages > 1) throw new Rejection(Close.invalidFrame);
    update(socket, { rendezvous, received, messages });
    if (data.length === 0) return;
    const [peer] = others;
    if (!peer) throw new Rejection(Close.peerLeft);
    send(peer, message);
  }
  #pairingPeers(socket, rendezvous) {
    return this.ctx.getWebSockets("pair").filter((other) => {
      const id = connection(other).rendezvous;
      return other !== socket && other.readyState === WebSocket.OPEN && id && isEqual(id, rendezvous);
    });
  }
  // --- Connections ---
  webSocketClose(socket) {
    this.#forget(socket);
  }
  webSocketError(socket) {
    this.#forget(socket);
  }
  #close(socket, code) {
    this.#forget(socket);
    update(socket, { isClosed: true });
    if (socket.readyState === WebSocket.OPEN) socket.close(code);
  }
  #forget(socket) {
    const { device, rendezvous } = connection(socket);
    if (device && this.#online.get(toHex(device)) === socket) {
      this.#online.delete(toHex(device));
      this.#tellConnected(this.#online.values());
    }
    if (rendezvous) {
      const peers = this.#pairingPeers(socket, rendezvous);
      if (peers.length === 1) for (const peer of peers) peer.close(Close.peerLeft);
    }
  }
};

// src/index.ts
var index_default = {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    if (request.method !== "GET") return new Response(null, { status: 404 });
    const { length } = env.SETUP_CODE ?? "";
    const isReady = length >= Limits.setupCodeLength && length <= Limits.setupCodeMaxLength;
    if (pathname === HEALTH_PATH) {
      return Response.json({
        service: "navette-relay",
        protocol: PROTOCOL_VERSION,
        version: RELAY_VERSION,
        ready: isReady
      });
    }
    if (!isRole(pathname.replace("/v1/", ""))) return new Response(null, { status: 404 });
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return new Response(null, { status: 426 });
    if (!isReady) return new Response(null, { status: 503 });
    const { success } = await env.CONNECTIONS.limit({ key: network(request.headers.get("CF-Connecting-IP") ?? "") });
    if (!success) return new Response(null, { status: 429 });
    return env.RELAY.get(env.RELAY.idFromName("relay")).fetch(request);
  }
};
export {
  Relay,
  index_default as default
};
