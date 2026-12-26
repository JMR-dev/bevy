// Follows an example that records itself with `recorder.js`, compares its images with those of Chromium
// on an NVIDIA GPU, and reports. For browsers that Playwright can't control.

import { appendFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { countDifferent } from './png.mts';

const references = join(import.meta.dirname, '../references/nvidia/chromium');

/** Another GPU draws edges a little differently. Pixels that differ by less don't count. */
const levels = 8;

/** The browser took too long to answer, or lost the page. */
export class NoAnswer extends Error {}

/** A page in a browser, however that is controlled. */
export interface BrowserPage {
  goTo(url: string): Promise<void>;
  /** Runs the body of a function in the page, and returns what it returns. */
  run<T>(script: string, ...args: unknown[]): Promise<T>;
  close(): Promise<void>;
}

interface Recording {
  lines: string[];
  errors: string[];
  finished: boolean;
  saving: number;
  images: string[];
  hasGpuAdapter: boolean;
}

/** What is wrong with an example, and whether that fails the job. */
export interface Result {
  build: string;
  problems: string[];
  fails: boolean;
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

/** Waits until an example has ended, and returns what it recorded. Saves each image at once. */
export async function followExample(page: BrowserPage, folder: string, seconds: number): Promise<Recording> {
  mkdirSync(folder, { recursive: true });
  const images: string[] = [];
  let recording: Recording | null = null;
  await waitUntil(async () => {
    recording = await page.run<Recording | null>(`
      const { recording } = window;
      return recording && { ...recording, images: recording.images.map(({ name }) => name) };`);
    for (const download of recording?.images.slice(images.length) ?? []) {
      const data = await page.run<string>('return window.recording.images[arguments[0]].data;', images.length);
      const name = download.replace(/^screenshot-/, '');
      writeFileSync(join(folder, name), Buffer.from(data, 'base64'));
      images.push(name);
    }
    return recording !== null && recording.saving === 0
      && (recording.finished || recording.errors.length > 0);
  }, seconds, 'The example').catch(error => {
    console.log(recording?.lines.join('\n'));
    throw error;
  });
  return { ...recording!, images };
}

/** Returns what is wrong with saved images. In each, `mostPixels` may differ. */
export function compareImages(folder: string, build: string, names: string[], mostPixels: number): string[] {
  const problems: string[] = [];
  const expected = new Set(readdirSync(join(references, build)));
  for (const name of names) {
    if (!expected.delete(name)) {
      problems.push(`${name} has no reference`);
      continue;
    }
    const [image, reference] = [join(folder, name), join(references, build, name)].map(file => readFileSync(file));
    const pixels = countDifferent(image, reference, levels);
    if (pixels > mostPixels) {
      problems.push(`${name} differs in ${pixels} pixels`);
    }
  }
  return [...problems, ...Array.from(expected, name => `${name} is missing`)];
}

/** Writes the results to the log and to the summary of the job. */
export function report(heading: string[], results: Result[], browser: string) {
  const lines = [
    ...heading,
    ...results.flatMap(({ build, problems, fails }) => [
      `- ${problems.length === 0 ? '✅' : fails ? '❌' : '⚠️'} ${build}`,
      ...problems.map(problem => `  - ${problem.split('\n')[0]}`),
    ]),
  ];
  console.log(lines.join('\n'));
  appendFileSync(process.env.GITHUB_STEP_SUMMARY ?? '/dev/null', `${lines.join('\n')}\n`);
  for (const { build, problems, fails } of results.filter(({ problems }) => problems.length > 0)) {
    console.log(`::${fails ? 'error' : 'warning'}::${build} in ${browser}: ${problems[0].split('\n')[0]}`);
  }
}
