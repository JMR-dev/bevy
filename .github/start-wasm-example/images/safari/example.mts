// Follows an example that records itself with `recorder.js`, in a browser that Playwright can't control.

import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { countDifferent } from './png.mts';

const references = join(import.meta.dirname, '../references/nvidia/chromium');

// Another GPU draws edges a little differently. The worst image has 198 such pixels of 230,400, at the
// shore of the atmosphere. Smaller changes are for the browsers that have references of their own
const tolerance = { levels: 8, pixels: 300 };

/** The browser took too long to answer, or lost the page. */
export class NoAnswer extends Error {}

/** A page in a browser, however that is controlled. */
export interface BrowserPage {
  goTo(url: string): Promise<void>;
  /** Runs the body of a function in the page, and returns what it returns. */
  run<T>(script: string, ...args: unknown[]): Promise<T>;
  close(): Promise<void>;
}

export interface Recording {
  lines: string[];
  errors: string[];
  finished: boolean;
  saving: number;
  images: string[];
  hasGpuAdapter: boolean;
}

export async function waitUntil(isTrue: () => Promise<boolean>, seconds: number, what: string) {
  const end = Date.now() + seconds * 1000;
  while (Date.now() < end) {
    if (await isTrue()) {
      return;
    }
    await sleep(1000);
  }
  throw new NoAnswer(`${what} isn't ready after ${seconds} s`);
}

/** Waits until an example has ended, and returns what it recorded. */
export async function waitForEnd(page: BrowserPage, seconds: number): Promise<Recording> {
  let recording: Recording | null = null;
  await waitUntil(async () => {
    recording = await page.run<Recording | null>(`
      const { recording } = window;
      return recording && { ...recording, images: recording.images.map(({ name }) => name) };`);
    return recording !== null && recording.saving === 0
      && (recording.finished || recording.errors.length > 0);
  }, seconds, 'The example');
  return recording!;
}

/** Saves the images that an example took, and returns their names. */
export async function saveImages(page: BrowserPage, folder: string, names: string[]): Promise<string[]> {
  mkdirSync(folder, { recursive: true });
  const saved: string[] = [];
  for (const [index, download] of names.entries()) {
    const name = download.replace(/^screenshot-/, '');
    const data = await page.run<string>('return window.recording.images[arguments[0]].data;', index);
    writeFileSync(join(folder, name), Buffer.from(data, 'base64'));
    saved.push(name);
  }
  return saved;
}

/** Returns what is wrong with saved images. */
export function compareImages(folder: string, build: string, names: string[]): string[] {
  const problems: string[] = [];
  const expected = new Set(readdirSync(join(references, build)));
  for (const name of names) {
    if (!expected.delete(name)) {
      problems.push(`${name} has no reference`);
      continue;
    }
    const [image, reference] = [join(folder, name), join(references, build, name)].map(file => readFileSync(file));
    const pixels = countDifferent(image, reference, tolerance.levels);
    if (pixels > tolerance.pixels) {
      problems.push(`${name} differs in ${pixels} pixels`);
    }
  }
  return [...problems, ...Array.from(expected, name => `${name} is missing`)];
}
