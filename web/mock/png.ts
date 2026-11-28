// A real PNG made in code (a gradient), for pictures in AI messages and the project.

import { deflateSync } from 'node:zlib';

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf: Buffer): number {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type: string, data: Buffer): Buffer {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

function rgb(hexColor: string): [number, number, number] {
  const v = parseInt(hexColor.replace('#', ''), 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
}

/** A `w`×`h` PNG going from colour `a` (top left) to `b` (bottom right), base64. */
export function gradientPng(w: number, h: number, a: string, b: string): string {
  const [r1, g1, b1] = rgb(a);
  const [r2, g2, b2] = rgb(b);
  return rgbPng(w, h, (x, y) => {
    const f = (x / Math.max(1, w - 1) + y / Math.max(1, h - 1)) / 2;
    return [Math.round(r1 + (r2 - r1) * f), Math.round(g1 + (g2 - g1) * f), Math.round(b1 + (b2 - b1) * f)];
  });
}

/**
 * A pretend diagram (two boxes and an arrow), or a strip for math, in the
 * colours asked for: what the mock answers `RenderMarkdownPicture` with.
 * `w`×`h` logical pixels, `scale` pixels each.
 */
export function sketchPng(w: number, h: number, scale: number, ground: string, ink: string, accent: string, math: boolean): string {
  const [bg, fg, ac] = [rgb(ground), rgb(ink), rgb(accent)];
  const W = Math.round(w * scale);
  const H = Math.round(h * scale);
  const s = scale;
  const box = (x: number, y: number, x0: number, y0: number, x1: number, y1: number) =>
    x >= x0 * s && x <= x1 * s && y >= y0 * s && y <= y1 * s && (x < (x0 + 2) * s || x > (x1 - 2) * s || y < (y0 + 2) * s || y > (y1 - 2) * s);
  return rgbPng(W, H, (x, y) => {
    if (math) {
      // A row of strokes, like a formula.
      const lx = x / s;
      const on = y > H * 0.3 && y < H * 0.7 && Math.floor(lx / 9) % 3 !== 2 && lx % 9 < 6 && lx > 8 && lx < w - 8;
      return on ? fg : bg;
    }
    if (box(x, y, 20, 40, 130, 100) || box(x, y, w - 130, 40, w - 20, 100)) return fg;
    const cy = 70 * s;
    if (y > cy - s && y < cy + s && x > 132 * s && x < (w - 134) * s) return ac;
    const tip = (w - 134) * s;
    if (x <= tip && x > tip - 8 * s && Math.abs(y - cy) < (tip - x) * 0.8) return ac;
    return bg;
  });
}

function rgbPng(w: number, h: number, pixel: (x: number, y: number) => [number, number, number]): string {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    const row = y * (w * 3 + 1);
    raw[row] = 0;
    for (let x = 0; x < w; x++) {
      const [r, g, b] = pixel(x, y);
      const o = row + 1 + x * 3;
      raw[o] = r;
      raw[o + 1] = g;
      raw[o + 2] = b;
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  const png = Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
  return png.toString('base64');
}
