// What the checks need, written from docs/protocol.md alone: it shares no code with the core, and only uses the
// cryptography of Node.js (plus HChaCha20, written below).
import assert from "node:assert/strict";
import * as crypto from "node:crypto";
import { readFileSync } from "node:fs";

export const read = (name) => JSON.parse(readFileSync(new URL(name, import.meta.url), "utf8"));
export const unhex = (text) => Buffer.from(text, "hex");
export const label = (name) => Buffer.from(`navette/v1/${name}\0`);
export const sha256 = (...parts) => crypto.createHash("sha256").update(Buffer.concat(parts)).digest();
export const uint = (value, bytes) => Buffer.from(BigInt(value).toString(16).padStart(2 * bytes, "0"), "hex");

// --- CBOR, only what the protocol uses ---
export const head = (major, n) => n < 24 ? Buffer.from([(major << 5) | n])
  : n < 0x100 ? Buffer.from([(major << 5) | 24, n])
  : n < 0x10000 ? Buffer.concat([Buffer.from([(major << 5) | 25]), uint(n, 2)])
  : n < 0x100000000 ? Buffer.concat([Buffer.from([(major << 5) | 26]), uint(n, 4)])
  : Buffer.concat([Buffer.from([(major << 5) | 27]), uint(n, 8)]);
export const encode = (v) => typeof v === "number" ? head(0, v)
  : Buffer.isBuffer(v) ? Buffer.concat([head(2, v.length), v])
  : typeof v === "string" ? Buffer.concat([head(3, Buffer.byteLength(v)), Buffer.from(v)])
  : Array.isArray(v) ? Buffer.concat([head(4, v.length), ...v.map(encode)])
  : Buffer.concat([head(5, v.size), ...[...v].flatMap(([k, x]) => [encode(k), encode(x)])]);
export const decode = (bytes) => {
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
export const secretKey = (type, raw) => crypto.createPrivateKey({ format: "der", type: "pkcs8", key: Buffer.concat([unhex(type === "ed25519" ? "302e020100300506032b657004220420" : "302e020100300506032b656e04220420"), raw]) });
export const publicKey = (type, raw) => crypto.createPublicKey({ format: "der", type: "spki", key: Buffer.concat([unhex(type === "ed25519" ? "302a300506032b6570032100" : "302a300506032b656e032100"), raw]) });
export const publicBytes = (secret) => crypto.createPublicKey(secret).export({ format: "der", type: "spki" }).subarray(-32);
export const deviceId = (identity) => sha256(label("device-id"), identity).subarray(0, 16);
export const verify = (identity, context, data, signature) =>
  assert.ok(crypto.verify(null, Buffer.concat([label(context), data]), publicKey("ed25519", identity), signature), context);

// --- HPKE, RFC 9180: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305, base mode ---
export const hmac = (key, data) => crypto.createHmac("sha256", key).update(data).digest();
export const extract = (suite, salt, name, ikm) => hmac(salt.length ? salt : Buffer.alloc(32), Buffer.concat([Buffer.from("HPKE-v1"), suite, Buffer.from(name), ikm]));
export const expand = (suite, prk, name, info, length) => {
  const full = Buffer.concat([uint(length, 2), Buffer.from("HPKE-v1"), suite, Buffer.from(name), info]);
  let [block, out] = [Buffer.alloc(0), Buffer.alloc(0)];
  for (let i = 1; out.length < length; i++) { block = hmac(prk, Buffer.concat([block, full, Buffer.from([i])])); out = Buffer.concat([out, block]); }
  return out.subarray(0, length);
};
export const chacha = (key, nonce, aad, sealed) => {
  const cipher = crypto.createDecipheriv("chacha20-poly1305", key, nonce, { authTagLength: 16 });
  cipher.setAAD(aad).setAuthTag(sealed.subarray(-16));
  return Buffer.concat([cipher.update(sealed.subarray(0, -16)), cipher.final()]);
};
export const hpkeOpen = (secret, enc, info, aad, sealed) => {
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
export const hchacha = (key, nonce) => {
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
export const seal = (key, nonce, aad, chunk) => {
  const cipher = crypto.createCipheriv("chacha20-poly1305", hchacha(key, nonce), Buffer.concat([Buffer.alloc(4), nonce.subarray(16)]), { authTagLength: 16 });
  cipher.setAAD(aad);
  return Buffer.concat([cipher.update(chunk), cipher.final(), cipher.getAuthTag()]);
};
export const unseal = (key, nonce, aad, sealed) => chacha(hchacha(key, nonce), Buffer.concat([Buffer.alloc(4), nonce.subarray(16)]), aad, sealed);
export const hkdf = (key, salt, name) => Buffer.from(crypto.hkdfSync("sha256", key, salt, label(name), 32));
