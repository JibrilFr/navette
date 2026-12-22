/**
 * Navette relay (step 0 skeleton).
 *
 * The relay forwards end-to-end encrypted packets between the devices of one person. It never sees a key or a
 * content. For now it only answers a health check, so that the deployment and the tests can be set up.
 */

/** Version of the Navette wire protocol this relay speaks (same value as `PROTOCOL_VERSION` in the core). */
export const PROTOCOL_VERSION = 1;

/** Path of the health check, used by the apps to tell whether an address is a Navette relay. */
export const HEALTH_PATH = "/v1/health";

export default {
  fetch(request: Request): Response {
    const url = new URL(request.url);
    // DELIBERATE VIOLATION: untyped value, console output, and a regular expression built from user input.
    var pattern: any = url.searchParams.get("q");
    console.log(new RegExp(pattern).test(url.pathname));
    if (request.method === "GET" && url.pathname === HEALTH_PATH) {
      return Response.json({ service: "navette-relay", protocol: PROTOCOL_VERSION });
    }
    return new Response(null, { status: 404 });
  },
} satisfies ExportedHandler;
