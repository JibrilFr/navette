// Verifies navette-v1.json and navette-book-v1.json from docs/protocol.md alone. Run: node core/tests/vectors/check.mjs
import assert from "node:assert/strict";
import "./check-book.mjs";
import { decode, deviceId, encode, hpkeOpen, label, publicBytes, read, seal, secretKey, sha256, uint, unhex, verify } from "./lib.mjs";

const vectors = read("navette-v1.json");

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
