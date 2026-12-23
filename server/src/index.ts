/**
 * Navette relay: forwards end-to-end encrypted packets between the devices of one person, and keeps them until they
 * are delivered. It never sees a key, a content or a name (`docs/protocol.md` §8).
 */

import { Limits } from "./frames";
import { isRole } from "./relay";

export { Relay } from "./relay";

/** Version of the Navette wire protocol this relay speaks (same value as `PROTOCOL_VERSION` in the core). */
export const PROTOCOL_VERSION = 1;

/** Path of the health check, used by the apps to tell whether an address is a Navette relay. */
export const HEALTH_PATH = "/v1/health";

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const { pathname } = new URL(request.url);
    if (request.method !== "GET") return new Response(null, { status: 404 });
    // Without a long enough code, anybody could claim the relay.
    const isReady = (env.SETUP_CODE ?? "").length >= Limits.setupCodeLength;
    if (pathname === HEALTH_PATH) {
      return Response.json({ service: "navette-relay", protocol: PROTOCOL_VERSION, ready: isReady });
    }
    if (!isRole(pathname.replace("/v1/", ""))) return new Response(null, { status: 404 });
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return new Response(null, { status: 426 });
    if (!isReady) return new Response(null, { status: 503 });
    const { success } = await env.CONNECTIONS.limit({ key: network(request.headers.get("CF-Connecting-IP") ?? "") });
    if (!success) return new Response(null, { status: 429 });
    // A relay serves one network, so everything happens in one place.
    return env.RELAY.get(env.RELAY.idFromName("relay")).fetch(request);
  },
} satisfies ExportedHandler<Env>;

/** One home has one IPv4 address, but many IPv6 addresses that share their first half. */
function network(address: string): string {
  return address.includes(":") ? address.split(":").slice(0, 4).join(":") : address;
}
