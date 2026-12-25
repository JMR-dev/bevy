// Checks the comparison of images for Safari against what a browser reads from the same files.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { countDifferent, decodePng } from './png.mts';

const folder = join(__dirname, '../references/nvidia/chromium/webgl2/testbed_ui');

test('images have the colors that a browser sees', async ({ page }) => {
  for (const name of ['LinearGradient.png', 'Text.png', 'ViewportNode.png']) {
    const file = readFileSync(join(folder, name));
    const seen = await page.evaluate(async data => {
      const image = new Image();
      image.src = `data:image/png;base64,${data}`;
      await image.decode();
      const context = new OffscreenCanvas(image.width, image.height).getContext('2d')!;
      context.drawImage(image, 0, 0);
      const { data: colors } = context.getImageData(0, 0, image.width, image.height);
      // A sum in which the place of each color counts, and not its opacity
      return colors.reduce((sum, color, index) => index % 4 === 3 ? sum : (sum * 31 + color) % 1_000_003, 0);
    }, file.toString('base64'));
    const sum = decodePng(file).colors.reduce((sum, color) => (sum * 31 + color) % 1_000_003, 0);
    expect(sum, name).toBe(seen);
  }
});

test('only pixels that differ by enough count', () => {
  const [text, grid] = ['Text.png', 'Grid.png'].map(name => readFileSync(join(folder, name)));
  expect(countDifferent(text, text, 0)).toBe(0);
  expect(countDifferent(text, grid, 0)).toBeGreaterThan(countDifferent(text, grid, 8));
  expect(countDifferent(text, grid, 8)).toBeGreaterThan(300);
  expect(countDifferent(text, grid, 255)).toBe(0);
});
