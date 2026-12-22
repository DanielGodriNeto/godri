// node --test scripts/png-diff.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { decode, diff, encodeRgb } from './png-diff.mjs';

const image = (width, height, pixels) => decode(encodeRgb(width, height, Buffer.from(pixels.flat())));

test('encode and decode keep the pixels', () => {
  const img = image(2, 1, [[1, 2, 3], [250, 251, 252]]);
  assert.equal(img.width, 2);
  assert.deepEqual([...img.px], [1, 2, 3, 250, 251, 252]);
});

test('equal images give 0% and tolerance hides small changes', () => {
  const a = image(2, 1, [[10, 10, 10], [10, 10, 10]]);
  const near = image(2, 1, [[10, 10, 10], [20, 10, 10]]);
  assert.equal(diff(a, a).percent, 0);
  assert.equal(diff(a, near, 16).percent, 0);
  assert.equal(diff(a, near, 0).percent, 50);
});

test('a size mismatch counts the extra area', () => {
  const a = image(1, 1, [[0, 0, 0]]);
  const b = image(2, 1, [[0, 0, 0], [0, 0, 0]]);
  assert.equal(diff(a, b).percent, 50);
});

test('rejects a file that is not a PNG', () => {
  assert.throws(() => decode(Buffer.from('not a png at all')), /not a PNG/);
});
