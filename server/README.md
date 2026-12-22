# Navette relay

The relay Navette's apps talk through: a Cloudflare Worker that forwards end-to-end encrypted packets between your devices, without being able to read them.

Status: skeleton. It only answers a health check (`GET /v1/health`).

## Develop

Requires Node.js (LTS).

```sh
npm ci              # install the exact versions of package-lock.json
npm run check       # format and lint (Biome)
npm run typecheck   # TypeScript, strict mode
npm test            # tests inside workerd, Cloudflare's real runtime
npm run dev         # local relay on http://localhost:8787
```

After changing `wrangler.jsonc`, regenerate the runtime types with `npx wrangler types`.

## License

This folder is licensed under the **GNU Affero General Public License v3.0 or later** (see [LICENSE](LICENSE)), unlike the rest of the repository (GPL-3.0-or-later).
