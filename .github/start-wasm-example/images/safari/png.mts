// Compares images without a package, since only the Mac needs this. Playwright's comparison goes by how
// different colors look, and can't be told to ignore a number of levels.

import assert from 'node:assert/strict';
import { inflateSync } from 'node:zlib';

const bytesPerPixel = 3;

/** What each filter of PNG adds to a byte, from those to the left, above, and above on the left. */
const filters: ((left: number, up: number, corner: number) => number)[] = [
  () => 0,
  left => left,
  (_, up) => up,
  (left, up) => (left + up) >> 1,
  (left, up, corner) => {
    const distance = (value: number) => Math.abs(left + up - corner - value);
    const nearest = distance(up) <= distance(corner) ? up : corner;
    return distance(left) <= distance(nearest) ? left : nearest;
  },
];

/** The colors of an image as Bevy saves it, one byte for each of red, green and blue. */
export function decodePng(file: Buffer) {
  const [width, height] = [file.readUInt32BE(16), file.readUInt32BE(20)];
  assert.equal(file.toString('hex', 24, 29), '0802000000', 'the image has 8 bits for each of RGB');
  const parts: Buffer[] = [];
  for (let start = 8; start < file.length;) {
    const length = file.readUInt32BE(start);
    if (file.toString('latin1', start + 4, start + 8) === 'IDAT') {
      parts.push(file.subarray(start + 8, start + 8 + length));
    }
    start += length + 12;
  }
  return { width, height, colors: unfilter(inflateSync(Buffer.concat(parts)), width * bytesPerPixel) };
}

/** Each row starts with the number of its filter. */
function unfilter(data: Buffer, rowLength: number): Buffer {
  const rows = data.length / (rowLength + 1);
  const colors = Buffer.alloc(rows * rowLength);
  for (let row = 0; row < rows; row++) {
    const filter = filters[data[row * (rowLength + 1)]];
    for (let column = 0; column < rowLength; column++) {
      const at = row * rowLength + column;
      const isFirst = column < bytesPerPixel;
      const left = isFirst ? 0 : colors[at - bytesPerPixel];
      const up = row === 0 ? 0 : colors[at - rowLength];
      const corner = isFirst || row === 0 ? 0 : colors[at - rowLength - bytesPerPixel];
      // A buffer keeps the lowest byte only, as PNG wants it
      colors[at] = data[at + row + 1] + filter(left, up, corner);
    }
  }
  return colors;
}

/** How many pixels differ by more than this many of 256 levels in any color. */
export function countDifferent(one: Buffer, other: Buffer, levels: number): number {
  const [first, second] = [decodePng(one), decodePng(other)];
  if (first.width !== second.width || first.height !== second.height) {
    return Infinity;
  }
  let count = 0;
  for (let at = 0; at < first.colors.length; at += bytesPerPixel) {
    const differs = (color: number) => Math.abs(first.colors[at + color] - second.colors[at + color]) > levels;
    count += differs(0) || differs(1) || differs(2) ? 1 : 0;
  }
  return count;
}
