// The engine's wasm is over Cloudflare's 25 MiB a file, so it is uploaded as
// Brotli and index.js says so. Wrangler runs this before every deploy.
import { readFileSync, writeFileSync } from 'node:fs';
import { brotliCompressSync } from 'node:zlib';

const file = 'build/web/pkg/lumit_bridge_bg.wasm';
const bytes = readFileSync(file);
// Only a file still starting "\0asm", so running twice does no harm.
if (bytes.readUInt32BE(0) === 0x0061736d) writeFileSync(file, brotliCompressSync(bytes));
