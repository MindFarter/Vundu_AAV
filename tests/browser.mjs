// Checks that the browser decoder makes exactly the same pictures as the app, and times it.
// node tests/browser.mjs film.vav   (needs player/build.sh and cargo build --release first)
import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
const root = new URL("..", import.meta.url).pathname, film = process.argv[2], d = readFileSync(film), v = new DataView(d.buffer, d.byteOffset);
const m = (await WebAssembly.instantiate(readFileSync(root + "target/wasm32-unknown-unknown/release/vav.wasm"), {})).instance.exports;
const y4m = execFileSync(root + "target/release/vundu-aav", ["decode", film, "-"], { maxBuffer: 2 ** 32 - 1 });
const w = v.getUint16(8, true), h = v.getUint16(10, true), deep = v.getUint8(5) > 0, size = w * h * 1.5 * (deep ? 2 : 1), at = Number(v.getBigUint64(24, true)), groups = v.getUint32(at + 4, true), p = m.vav_new(w, h, deep);
let o = y4m.indexOf(10) + 1, n = 0, ms = 0;
for (let i = 0; i < groups; i++) {
  const g = at + 8 + i * 24, from = Number(v.getBigUint64(g + 8, true)), len = v.getUint32(g + 16, true);
  const room = m.vav_room(p, len);
  new Uint8Array(m.memory.buffer, room, len).set(d.subarray(from, from + len));
  if (m.vav_check(p) >>> 0 !== v.getUint32(g + 20, true)) throw Error("group " + i + " is damaged");
  for (;;) {
    const t = performance.now(), r = m.vav_next(p);
    ms += performance.now() - t;
    if (!r) break;
    if (r < 0) throw Error("damaged at picture " + n);
    o += 6;
    if (Buffer.compare(Buffer.from(m.memory.buffer, m.vav_out(p), size), y4m.subarray(o, o += size))) throw Error("picture " + n + " is different");
    n++;
  }
}
console.log(`${n} pictures at ${w}x${h}, all the same. One worker: ${(n / ms * 1000).toFixed(0)} pictures a second`);
