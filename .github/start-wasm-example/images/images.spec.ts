// Compares what each example in `examples.json` renders with the references.

import { existsSync, readdirSync, rmSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { expect, test, type Page, type TestInfo } from '@playwright/test';
import { runExample } from '../run_example';
import { casesFor, projectOf } from './examples';
import { currentRenderer, renderers } from './renderers';

const references = join(__dirname, 'references');
const renderer = currentRenderer();

// Firefox says this once if a shader filters a shadow map. WebGL allows it, but not every GPU has to
// filter. The images show if one doesn't
const shadowFiltering = /Depth texture comparison requests \(e\.g\. `LINEAR`\) Filtering/;

// What browsers may report about an example
const knownErrors: Record<string, RegExp[]> = {
  'webgl2/deferred_rendering': [
    shadowFiltering,
    // `wgpu` can't copy the depth texture of the prepass with WebGL. Upstream knows, see
    // https://github.com/bevyengine/bevy/issues/9710. Chromium and WebKit, then Firefox
    /glCopyTexSubImage2D: Framebuffer is incomplete: Depth stencil texture in color attachment/,
    /copyTexSubImage: Framebuffer (not|must be) complete/,
  ],
  'webgl2/extended_material': [shadowFiltering],
  'webgl2/testbed_3d': [shadowFiltering],
  'webgl2/testbed_ui': [shadowFiltering],
  'webgl2/tonemapping': [shadowFiltering],
};

// For examples that need more tolerance than `playwright.config.ts` gives
const tolerances: Record<string, { maxDiffPixels: number }> = {
  // Mesa's software renderer encodes sRGB with `rsqrtps`, which Intel and AMD round differently. That
  // is one level of 256, but FXAA makes more of it at edges: 70 pixels on GitHub's runners
  'software/webgl2/deferred_rendering': { maxDiffPixels: 150 },
};

for (const testCase of casesFor(renderer)) {
  const { api, browser, example } = testCase;
  const tolerance = tolerances[`${renderer}/${api}/${example}`];
  test(`${example} with ${api} in ${browser}`, { tag: `@${projectOf(testCase)}` }, async ({ page }, testInfo) => {
    const images = await render(page, `${api}/${example}`);
    const folder = [renderer, browser, api, example];
    if (isUpdate(testInfo)) {
      rmSync(join(references, ...folder), { recursive: true, force: true });
    }
    for (const [name, image] of images) {
      expect.soft(image).toMatchSnapshot([...folder, name], tolerance);
    }
    expect([...images.keys()].sort()).toEqual(filesIn(join(references, ...folder)));
  });
}

test('every reference belongs to an example, and every example has some', ({}, testInfo) => {
  test.skip(isUpdate(testInfo), 'the references are being written');

  const expected = Object.keys(renderers).flatMap(name =>
    casesFor(name).map(({ api, browser, example }) => join(name, browser, api, example)));
  expect(foldersIn(references, 4)).toEqual(expected.sort());
});

/** Runs a build until it exits, and returns the images it took by their file names. */
async function render(page: Page, build: string): Promise<Map<string, Buffer>> {
  const downloads: Promise<[string, Buffer]>[] = [];
  let taken = 0;
  let adapter = '';
  page.on('download', download => {
    const name = download.suggestedFilename().replace(/^screenshot-/, '');
    downloads.push(download.path().then(async path => [name, await readFile(path)]));
  });
  page.on('console', message => {
    const text = message.text();
    taken += text.includes('Screenshot saved to') ? 1 : 0;
    adapter ||= text.match(/AdapterInfo \{ name: "([^"]*)"/)?.[1] ?? '';
  });
  expect(await runExample(page, `/?build=${build}`, knownErrors[build])).toEqual([]);

  // WebKit names every renderer like this, and Chromium gives none with WebGPU
  if (!['Apple GPU', ''].includes(adapter)) {
    expect(adapter).toMatch(renderers[renderer].name);
  }
  expect(taken, 'the example takes images').toBeGreaterThan(0);
  await expect.poll(() => downloads.length, 'every image arrives').toBe(taken);
  const images = new Map(await Promise.all(downloads));
  expect(images.size, 'no two images share a name').toBe(taken);
  return images;
}

function isUpdate(testInfo: TestInfo) {
  return testInfo.config.updateSnapshots !== 'none';
}

function filesIn(folder: string) {
  return existsSync(folder) ? readdirSync(folder).sort() : [];
}

/** All folders this many levels below `folder`, relative to it. */
function foldersIn(folder: string, levels: number): string[] {
  let folders = [''];
  for (let level = 0; level < levels; level++) {
    folders = folders.flatMap(parent =>
      filesIn(join(folder, parent)).map(name => join(parent, name)));
  }
  return folders.sort();
}
