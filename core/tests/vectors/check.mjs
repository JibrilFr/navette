// Verifies navette-v1.json from docs/protocol.md alone: it shares no code with the core, and only uses the
// cryptography of Node.js (plus HChaCha20, written below). Run: node core/tests/vectors/check.mjs
import assert from "node:assert/strict";
import * as crypto from "node:crypto";
import { readFileSync } from "node:fs";

const vectors = JSON.parse(readFileSync(new URL("navette-v1.json", import.meta.url), "utf8"));
const unhex = (text) => Buffer.from(text, "hex");
const label = (name) => Buffer.from(`navette/v1/${name}\0`);
const sha256 = (...parts) => crypto.createHash("sha256").update(Buffer.concat(parts)).digest();
const uint = (value, bytes) => Buffer.from(BigInt(value).toString(16).padStart(2 * bytes, "0"), "hex");

// --- CBOR, only what the protocol uses ---
const head = (major, n) => n < 24 ? Buffer.from([(major << 5) | n])
  : n < 0x100 ? Buffer.from([(major << 5) | 24, n])
  : n < 0x10000 ? Buffer.concat([Buffer.from([(major << 5) | 25]), uint(n, 2)])
  : n < 0x100000000 ? Buffer.concat([Buffer.from([(major << 5) | 26]), uint(n, 4)])
  : Buffer.concat([Buffer.from([(major << 5) | 27]), uint(n, 8)]);
const encode = (v) => typeof v === "number" ? head(0, v)
  : Buffer.isBuffer(v) ? Buffer.concat([head(2, v.length), v])
  : typeof v === "string" ? Buffer.concat([head(3, Buffer.byteLength(v)), Buffer.from(v)])
  : Array.isArray(v) ? Buffer.concat([head(4, v.length), ...v.map(encode)])
  : Buffer.concat([head(5, v.size), ...[...v].flatMap(([k, x]) => [encode(k), encode(x)])]);
const decode = (bytes) => {
  let at = 0;
  const next = () => {
    const first = bytes[at++];
    const [major, short] = [first >> 5, first & 31];
    let n = short;
    if (short >= 24) { const size = 1 << (short - 24); n = Number(BigInt(`0x${bytes.subarray(at, at + size).toString("hex")}`)); at += size; }
    if (major === 0) return n;
    if (major === 2 || major === 3) { const part = bytes.subarray(at, at + n); at += n; return major === 2 ? Buffer.from(part) : part.toString(); }
    if (major === 4) return Array.from({ length: n }, next);
    assert.equal(major, 5);
    return new Map(Array.from({ length: n }, () => [next(), next()]));
  };
  const value = next();
  assert.equal(at, bytes.length);
  assert.deepEqual(encode(value), bytes, "deterministic encoding");
  return value;
};

// --- Keys ---
const secretKey = (type, raw) => crypto.createPrivateKey({ format: "der", type: "pkcs8", key: Buffer.concat([unhex(type === "ed25519" ? "302e020100300506032b657004220420" : "302e020100300506032b656e04220420"), raw]) });
const publicKey = (type, raw) => crypto.createPublicKey({ format: "der", type: "spki", key: Buffer.concat([unhex(type === "ed25519" ? "302a300506032b6570032100" : "302a300506032b656e032100"), raw]) });
const publicBytes = (secret) => crypto.createPublicKey(secret).export({ format: "der", type: "spki" }).subarray(-32);
const deviceId = (identity) => sha256(label("device-id"), identity).subarray(0, 16);
const verify = (identity, context, data, signature) =>
  assert.ok(crypto.verify(null, Buffer.concat([label(context), data]), publicKey("ed25519", identity), signature), context);

// --- HPKE, RFC 9180: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305, base mode ---
const hmac = (key, data) => crypto.createHmac("sha256", key).update(data).digest();
const extract = (suite, salt, name, ikm) => hmac(salt.length ? salt : Buffer.alloc(32), Buffer.concat([Buffer.from("HPKE-v1"), suite, Buffer.from(name), ikm]));
const expand = (suite, prk, name, info, length) => {
  const full = Buffer.concat([uint(length, 2), Buffer.from("HPKE-v1"), suite, Buffer.from(name), info]);
  let [block, out] = [Buffer.alloc(0), Buffer.alloc(0)];
  for (let i = 1; out.length < length; i++) { block = hmac(prk, Buffer.concat([block, full, Buffer.from([i])])); out = Buffer.concat([out, block]); }
  return out.subarray(0, length);
};
const chacha = (key, nonce, aad, sealed) => {
  const cipher = crypto.createDecipheriv("chacha20-poly1305", key, nonce, { authTagLength: 16 });
  cipher.setAAD(aad).setAuthTag(sealed.subarray(-16));
  return Buffer.concat([cipher.update(sealed.subarray(0, -16)), cipher.final()]);
};
const hpkeOpen = (secret, enc, info, aad, sealed) => {
  const none = Buffer.alloc(0);
  const kem = unhex("4b454d0020");
  const dh = crypto.diffieHellman({ privateKey: secret, publicKey: publicKey("x25519", enc) });
  const shared = expand(kem, extract(kem, none, "eae_prk", dh), "shared_secret", Buffer.concat([enc, publicBytes(secret)]), 32);
  const suite = unhex("48504b45002000010003");
  const context = Buffer.concat([Buffer.from([0]), extract(suite, none, "psk_id_hash", none), extract(suite, none, "info_hash", info)]);
  const prk = extract(suite, shared, "secret", none);
  return chacha(expand(suite, prk, "key", context, 32), expand(suite, prk, "base_nonce", context, 12), aad, sealed);
};

// --- XChaCha20-Poly1305: HChaCha20, then the usual construction ---
const hchacha = (key, nonce) => {
  const s = new Uint32Array(16);
  s.set([0x61707865, 0x3320646e, 0x79622d32, 0x6b206574]);
  for (let i = 0; i < 8; i++) s[4 + i] = key.readUInt32LE(4 * i);
  for (let i = 0; i < 4; i++) s[12 + i] = nonce.readUInt32LE(4 * i);
  const turn = (x, n) => (x << n) | (x >>> (32 - n));
  const quarter = (a, b, c, d) => {
    s[a] += s[b]; s[d] = turn(s[d] ^ s[a], 16); s[c] += s[d]; s[b] = turn(s[b] ^ s[c], 12);
    s[a] += s[b]; s[d] = turn(s[d] ^ s[a], 8); s[c] += s[d]; s[b] = turn(s[b] ^ s[c], 7);
  };
  for (let i = 0; i < 10; i++) {
    quarter(0, 4, 8, 12); quarter(1, 5, 9, 13); quarter(2, 6, 10, 14); quarter(3, 7, 11, 15);
    quarter(0, 5, 10, 15); quarter(1, 6, 11, 12); quarter(2, 7, 8, 13); quarter(3, 4, 9, 14);
  }
  const out = Buffer.alloc(32);
  [0, 1, 2, 3, 12, 13, 14, 15].forEach((word, i) => out.writeUInt32LE(s[word], 4 * i));
  return out;
};
const seal = (key, nonce, aad, chunk) => {
  const cipher = crypto.createCipheriv("chacha20-poly1305", hchacha(key, nonce), Buffer.concat([Buffer.alloc(4), nonce.subarray(16)]), { authTagLength: 16 });
  cipher.setAAD(aad);
  return Buffer.concat([cipher.update(chunk), cipher.final(), cipher.getAuthTag()]);
};

// --- The announcement ---
const [senderKey, receiverKey] = [vectors.sender_identity_seed, vectors.receiver_identity_seed].map((seed) => publicBytes(secretKey("ed25519", unhex(seed))));
const receiveSecret = secretKey("x25519", unhex(vectors.receive_key_secret));
const [announced, announcedSignature] = decode(unhex(vectors.announcement));
verify(receiverKey, "receive-key", encode(announced), announcedSignature);
assert.deepEqual(announced.get(1), unhex(vectors.network_id));
assert.deepEqual(announced.get(2), deviceId(receiverKey));
assert.deepEqual(announced.get(5), publicBytes(receiveSecret));
const day = 86400000;
assert.equal(announced.get(6), (announced.get(4) + 1) * day + day + day); // end of the epoch, 24 h of retention, 1 day

// --- The sealed item ---
const sealedBytes = unhex(vectors.sealed_item);
const sealed = decode(sealedBytes);
const [header, [envelope], signature] = [1, 2, 3].map((key) => sealed.get(key));
verify(senderKey, "item", encode([header, [envelope]]), signature);
assert.deepEqual(header.get(5), deviceId(senderKey));
const info = Buffer.concat([label("envelope"), encode([header.get(4), header.get(5), envelope.get(1), header.get(3), envelope.get(2), header.get(2)])]);
const contentKey = hpkeOpen(receiveSecret, envelope.get(3), info, sha256(label("header"), encode(header)), envelope.get(4));
assert.deepEqual(header.get(8), sha256(label("key-commitment"), contentKey));

// --- The content: rebuilt from the specification, encrypted, and compared through the signed digest ---
const content = Buffer.from(vectors.content_repeats_9000_times.repeat(9000));
const plain = encode([new Map([[1, 2], [2, 2], [3, "text/plain"], [4, "note.txt"]]), content]);
const n = plain.length + 1;
const exponent = Math.floor(Math.log2(n));
const step = 2 ** (exponent - Math.floor(Math.log2(exponent)) - 1);
const padded = Buffer.alloc(Math.ceil(n / step) * step);
plain.copy(padded);
padded[plain.length] = 0x80;
assert.equal(header.get(10), padded.length);
const count = Math.ceil(padded.length / 65536);
assert.equal(header.get(11), count);
const aad = Buffer.concat([label("chunk"), header.get(3), uint(padded.length, 8), uint(count, 4)]);
const chunks = Array.from({ length: count }, (_, i) =>
  seal(contentKey, Buffer.concat([header.get(9), uint(i, 4), Buffer.from([i === count - 1 ? 1 : 0])]), aad, padded.subarray(65536 * i, 65536 * (i + 1))));
assert.deepEqual(header.get(12), sha256(label("ciphertext"), ...chunks));
assert.deepEqual(chunks.map((chunk) => chunk.subarray(-16).toString("hex")), vectors.chunk_tags);

// --- The acknowledgement ---
const [ack, ackSignature] = decode(unhex(vectors.ack));
verify(receiverKey, "ack", encode(ack), ackSignature);
assert.deepEqual([ack.get(1), ack.get(2), ack.get(3), ack.get(5)], [header.get(3), sha256(label("sealed-item"), sealedBytes), deviceId(receiverKey), 0]);
console.log("navette-v1.json follows the specification");
