// Only the engine's wasm comes through here (run_worker_first in
// wrangler.jsonc). It is stored as Brotli (compress.mjs), so say so and send
// the bytes as they are.
export default {
  async fetch(request, env) {
    const stored = await env.ASSETS.fetch(request);
    const response = new Response(stored.body, {
      status: stored.status,
      headers: stored.headers,
      encodeBody: 'manual',
    });
    response.headers.set('Content-Encoding', 'br');
    return response;
  },
};
