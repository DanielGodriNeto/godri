// Pixel diff of two PNGs with the standard library only.
// usage: node scripts/png-diff.mjs <a.png> <b.png> <diff.png> [tolerance 0-255]
import { readFileSync, writeFileSync } from 'node:fs';
import { deflateSync, inflateSync } from 'node:zlib';
import { pathToFileURL } from 'node:url';

const SIGNATURE = Buffer.from('89504e470d0a1a0a', 'hex');

// 8-bit RGB or RGBA, not interlaced: what Chrome and System.Drawing write.
export function decode(buf) {
  if (!buf.subarray(0, 8).equals(SIGNATURE)) throw new Error('not a PNG');
  let width = 0, height = 0, channels = 0;
  const idat = [];
  for (let at = 8; at < buf.length;) {
    const size = buf.readUInt32BE(at), type = buf.toString('latin1', at + 4, at + 8);
    const data = buf.subarray(at + 8, at + 8 + size);
    if (type === 'IHDR') {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      channels = { 2: 3, 6: 4 }[data[9]];
      if (data[8] !== 8 || !channels || data[12]) throw new Error('unsupported PNG (need 8-bit RGB/RGBA, not interlaced)');
    } else if (type === 'IDAT') idat.push(data);
    at += 12 + size;
  }
  const raw = inflateSync(Buffer.concat(idat)), stride = width * channels;
  const px = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const i = y * stride + x;
      const a = x >= channels ? px[i - channels] : 0;
      const b = y ? px[i - stride] : 0;
      const c = y && x >= channels ? px[i - stride - channels] : 0;
      let add = 0;
      if (filter === 1) add = a;
      else if (filter === 2) add = b;
      else if (filter === 3) add = (a + b) >> 1;
      else if (filter === 4) {
        const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        add = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      px[i] = raw[y * (stride + 1) + 1 + x] + add;
    }
  }
  return { width, height, channels, px };
}

const CRC = Uint32Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n >>> 0;
});

function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type, 'latin1'), data]);
  let crc = 0xffffffff;
  for (const byte of body) crc = CRC[(crc ^ byte) & 255] ^ (crc >>> 8);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE((crc ^ 0xffffffff) >>> 0, out.length - 4);
  return out;
}

export function encodeRgb(width, height, rgb) {
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head.set([8, 2], 8);
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y++) rgb.copy(raw, y * (width * 3 + 1) + 1, y * width * 3, (y + 1) * width * 3);
  return Buffer.concat([SIGNATURE, chunk('IHDR', head), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

// Differing pixels are red over a faded copy of `a`. Area present in only one image counts as different.
export function diff(a, b, tolerance = 16) {
  const width = Math.max(a.width, b.width), height = Math.max(a.height, b.height);
  const out = Buffer.alloc(width * height * 3);
  let changed = 0;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const inA = x < a.width && y < a.height, inB = x < b.width && y < b.height;
      const i = (y * a.width + x) * a.channels, j = (y * b.width + x) * b.channels, o = (y * width + x) * 3;
      let differs = !inA || !inB;
      for (let k = 0; k < 3 && !differs; k++) differs = Math.abs(a.px[i + k] - b.px[j + k]) > tolerance;
      if (differs) { changed++; out.set([255, 0, 0], o); continue; }
      const grey = 160 + ((a.px[i] + a.px[i + 1] + a.px[i + 2]) >> 3);
      out.set([grey, grey, grey], o);
    }
  }
  return { percent: (changed * 100) / (width * height), width, height, png: encodeRgb(width, height, out) };
}

export function diffFiles(a, b, out, tolerance) {
  const result = diff(decode(readFileSync(a)), decode(readFileSync(b)), tolerance);
  writeFileSync(out, result.png);
  return result;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [a, b, out, tolerance] = process.argv.slice(2);
  if (!out) { console.error('usage: node scripts/png-diff.mjs <a.png> <b.png> <diff.png> [tolerance]'); process.exit(2); }
  console.log(`diff ${diffFiles(a, b, out, tolerance === undefined ? undefined : Number(tolerance)).percent.toFixed(2)}%`);
}
