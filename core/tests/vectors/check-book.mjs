// Verifies navette-book-v1.json: a separate implementation of the device book, written from docs/protocol.md §4 and §12.
import assert from "node:assert/strict";
import { decode, deviceId, encode, hkdf, hpkeOpen, label, publicBytes, read, secretKey, sha256, unhex, unseal, verify } from "./lib.mjs";

const vectors = read("navette-book-v1.json");
const networkId = unhex(vectors.network_id);
const [GENESIS, ADD, REMOVE, RENAME, NEW_SECRET, RESET] = [0, 1, 2, 3, 7, 8];
const RECOVERY = "recovery";
const hex = (value) => (Buffer.isBuffer(value) ? value.toString("hex") : value);

// --- §12.1: the recovery key ---
const recoveryKeys = (entropy) => {
  const none = Buffer.alloc(0);
  const wrap = secretKey("x25519", hkdf(unhex(entropy), none, "recovery-wrap"));
  return { wrap, sign: publicBytes(secretKey("ed25519", hkdf(unhex(entropy), none, "recovery-sign"))) };
};
const recoveries = [vectors.recovery_entropy, vectors.new_recovery_entropy].map(recoveryKeys);

// The words carry the entropy and its checksum, 11 bits each; the lists themselves are BIP-39's.
for (const language of ["english", "french"]) {
  const bytes = unhex(vectors.recovery_words.entropy);
  const list = (await import("node:fs")).readFileSync(new URL(`../../src/words/${language}.txt`, import.meta.url), "utf8").split(/\r?\n/);
  const bits = [...bytes].map((byte) => byte.toString(2).padStart(8, "0")).join("");
  const checksum = (await import("node:crypto")).createHash("sha256").update(bytes).digest()[0].toString(2).padStart(8, "0").slice(0, 4);
  const words = (bits + checksum).match(/.{11}/g).map((index) => list[Number.parseInt(index, 2)]);
  assert.equal(vectors.recovery_words[language].normalize("NFKD"), words.join(" ").normalize("NFKD"));
}

// --- §4.1 and §4.3: the entries ---
const devicesOf = ({ operation, body }) =>
  operation === GENESIS || operation === RESET ? [body.get(3)].flat() : operation === ADD ? [body] : [];
const readBook = (encoded) => {
  const entries = new Map();
  for (const bytes of encoded.map(unhex)) {
    const [fields, signature] = decode(bytes);
    const entry = {
      id: hex(sha256(label("entry"), bytes)), parents: fields.get(2).map(hex), author: hex(fields.get(3)), lamport: fields.get(4),
      operation: fields.get(6), body: decode(fields.get(7)), before: new Set(),
    };
    for (const parent of entry.parents) {
      assert(entries.has(parent), "parents come first");
      entry.before = new Set([...entry.before, parent, ...entries.get(parent).before]);
    }
    const ancestors = [...entry.before].map((id) => entries.get(id));
    if (entry.operation === GENESIS) {
      assert.deepEqual(sha256(label("network-id"), unhex(entry.id)).subarray(0, 16), networkId);
    } else {
      assert.deepEqual(fields.get(1), networkId);
    }
    assert.equal(entry.lamport, Math.max(-1, ...entry.parents.map((id) => entries.get(id).lamport)) + 1);
    let key;
    if (entry.author === RECOVERY) {
      const generations = ancestors.filter((other) => other.operation === RESET).map((other) => [other.body.get(1), other.body.get(2)]);
      key = generations.sort((a, b) => b[0] - a[0])[0]?.[1] ?? ancestors.find((other) => other.operation === GENESIS).body.get(1);
    } else {
      key = [entry, ...ancestors].flatMap(devicesOf).find((device) => hex(device.get(1)) === entry.author).get(2);
    }
    verify(key, "book-entry", encode(fields), signature);
    for (const device of devicesOf(entry)) {
      assert.deepEqual(device.get(1), deviceId(device.get(2)));
      verify(device.get(2), "device", encode(new Map([1, 2, 3, 4, 5].map((field) => [field, device.get(field)]))), device.get(6));
    }
    entries.set(entry.id, entry);
  }
  return [...entries.values()];
};

// --- §4.5: the state ---
const compute = (all) => {
  const inOrder = (a, b) => a.lamport - b.lamport || (a.id < b.id ? -1 : 1);
  const precedes = (a, b) => b.before.has(a.id);
  const resets = all.filter((entry) => entry.operation === RESET).sort((a, b) => a.body.get(1) - b.body.get(1) || inOrder(a, b));
  const first = resets.at(-1) ?? all.find((entry) => entry.operation === GENESIS);
  const entries = all.filter((entry) => entry === first || precedes(first, entry)).sort(inOrder);
  const removals = entries.filter((entry) => entry.operation === REMOVE);
  const target = (removal) => hex(removal.body);
  const lists = (entry, device) => devicesOf(entry).some((record) => hex(record.get(1)) === device);

  const needsNone = (entry) => entry === first || entry.author === RECOVERY;
  const memberships = (entry) => entries.filter((addition) => precedes(addition, entry) && lists(addition, entry.author));
  const attackers = removals.filter((removal) => (needsNone(removal) || memberships(removal).length > 0)
    && entries.some((addition) => precedes(addition, removal) && lists(addition, target(removal))));
  const challenges = (removal, entry) => (removal !== entry && !precedes(removal, entry) && !precedes(entry, removal))
    || (precedes(removal, entry) && !entries.some((addition) => addition.author === RECOVERY && lists(addition, entry.author)
      && precedes(removal, addition) && precedes(addition, entry)));
  const against = (entry) => attackers.filter((removal) => target(removal) === entry.author);
  const cancelling = (addition, device) => (addition.author === RECOVERY || addition === first ? [] : attackers.filter((removal) =>
    target(removal) === device && precedes(removal, addition) && !entries.some((back) => back.author === RECOVERY
      && lists(back, device) && precedes(removal, back) && precedes(back, addition))));
  const attacking = (entry, stood) => (needsNone(entry) ? [] : against(entry).filter((removal) => removal !== entry
    && (challenges(removal, entry) || (precedes(entry, removal) && !stood.get(removal)?.has(entry)
      && against(entry).some((other) => precedes(other, removal) && challenges(other, entry))))));

  // A device stands exactly when the next entry it would make, knowing everything, stands.
  const listed = [...new Set(entries.flatMap(devicesOf).map((record) => hex(record.get(1))))];
  const next = new Map(listed.map((device) => [device, { author: device, before: new Set(entries.map((entry) => entry.id)) }]));

  const labelAll = (some, stood) => {
    const labels = new Map();
    const membership = (addition, device) => {
      const cancels = cancelling(addition, device).map((removal) => labels.get(removal));
      if (labels.get(addition) === "out" || cancels.includes("in")) return "out";
      return labels.get(addition) === "in" && cancels.every((other) => other === "out") ? "in" : undefined;
    };
    for (let size = -1; size !== labels.size;) {
      size = labels.size;
      for (const entry of some.filter((other) => !labels.has(other))) {
        const members = needsNone(entry) ? ["in"] : memberships(entry).map((addition) => membership(addition, entry.author));
        const attacks = attacking(entry, stood).filter((other) => some.includes(other)).map((other) => labels.get(other));
        if (members.every((other) => other === "out") || attacks.includes("in")) labels.set(entry, "out");
        else if (members.includes("in") && attacks.every((other) => other === "out")) labels.set(entry, "in");
      }
    }
    return labels;
  };
  // What stood among the ancestors of each removal: it could not settle anything about that.
  const stood = new Map();
  for (const removal of removals) {
    const past = labelAll(entries.filter((entry) => precedes(entry, removal)), stood);
    stood.set(removal, new Set([...past].filter(([, given]) => given === "in").map(([entry]) => entry)));
  }
  const labels = labelAll([...entries, ...next.values()], stood);

  const standing = entries.filter((entry) => labels.get(entry) === "in");
  const names = new Map();
  let secret = first;
  for (const entry of standing) {
    for (const record of devicesOf(entry)) {
      const device = hex(record.get(1));
      if (!names.has(device) || entry.author === RECOVERY) names.set(device, record.get(7) ?? null);
    }
    if (entry.operation === RENAME && names.has(hex(entry.body[0]))) names.set(hex(entry.body[0]), entry.body[1]);
    if (entry.operation === NEW_SECRET) secret = entry;
  }
  const active = new Map(listed.filter((device) => labels.get(next.get(device)) === "in").map((device) => [device, names.get(device)]));
  const paused = new Set(listed.filter((device) => !labels.has(next.get(device))));

  // §4.6: who knows the secret
  const sealed = secret.operation === GENESIS ? null : secret.operation === RESET ? secret.body.get(4) : secret.body;
  const knowers = new Set([...(sealed?.get(1).map((wrapped) => hex(wrapped.get(1))) ?? []), secret.author]);
  if (sealed?.has(2)) knowers.add(RECOVERY);
  else knowers.delete(RECOVERY);
  const mustKnow = [...active.keys(), RECOVERY];
  const stale = mustKnow.length !== knowers.size || mustKnow.some((other) => !knowers.has(other));
  return { active, paused, secret, stale };
};

const groupSecret = (entry, recipient, key) => {
  const sealed = entry.operation === RESET ? entry.body.get(4) : entry.body;
  const wrapped = recipient === RECOVERY ? sealed.get(2) : sealed.get(1).find((other) => hex(other.get(1)) === hex(recipient));
  const author = entry.author === RECOVERY ? RECOVERY : unhex(entry.author);
  const info = Buffer.concat([label("group-secret"), encode([networkId, recipient, author, entry.lamport])]);
  return hex(hpkeOpen(key, wrapped.get(2), info, Buffer.alloc(0), wrapped.get(3)));
};

for (const [name, expected] of Object.entries(vectors.books)) {
  const entries = readBook(expected.entries);
  const heads = entries.filter((entry) => !entries.some((other) => other.parents.includes(entry.id))).map((entry) => entry.id).sort();
  assert.equal(hex(sha256(label("book-head"), encode(heads.map(unhex)))), expected.book_head, name);
  const state = compute(entries);
  assert.deepEqual(Object.fromEntries(state.active), expected.active, name);
  assert.deepEqual([...state.paused].sort(), expected.paused, name);
  assert.equal(state.secret.id, expected.group_secret_entry, name);
  assert.equal(state.stale, expected.group_secret_is_stale, name);
  const key = recoveries[state.secret.operation === RESET ? 1 : 0].wrap;
  assert.equal(groupSecret(state.secret, RECOVERY, key), vectors.group_secrets[state.secret.id], name);
}

// --- §4.7: the last entry of the last book, sealed with the group secret that the phone received ---
const last = Object.values(vectors.books).at(-1);
const sealed = decode(unhex(vectors.sealed_entry_of_the_last_book));
const reset = readBook(last.entries).find((entry) => entry.id === last.group_secret_entry);
const phone = Buffer.from(Object.keys(vectors.books["1 three devices"].active).find((id) => vectors.books["1 three devices"].active[id] === "Téléphone"), "hex");
const secret = unhex(groupSecret(reset, phone, secretKey("x25519", unhex(vectors.phone_wrap_key))));
const place = Buffer.concat([networkId, sealed.get(1)]);
assert.equal(hex(sealed.get(1)), last.group_secret_entry);
const opened = unseal(hkdf(secret, place, "book-key"), sealed.get(2), place, sealed.get(3));
assert.equal(hex(opened), last.entries.at(-1));
console.log("navette-book-v1.json follows the specification");
