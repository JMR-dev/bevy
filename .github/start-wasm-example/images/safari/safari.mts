// Runs the examples that `examples.json` names for Safari, and compares their images with those of
// Chromium on an NVIDIA GPU. Playwright can't control Safari. For GitHub's Macs only: it ends Safari by
// force. `build.sh` has to run before. The images go to `target/safari`.

import { spawn, spawnSync } from 'node:child_process';
import { appendFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import groups from '../examples.json' with { type: 'json' };
import { countDifferent } from './png.mts';
import { NoAnswer, Session, isReady } from './webdriver.mts';

const site = 'http://127.0.0.1:8010';
const driverPort = '4445';
const driver = `http://localhost:${driverPort}`;
const references = join(import.meta.dirname, '../references/nvidia/chromium');
const out = join(import.meta.dirname, '../../../../target/safari');

/** The slowest took 35 seconds. */
const secondsForExample = 120;

// Another GPU draws edges a little differently. The worst image has 198 such pixels of 230,400, at the
// shore of the atmosphere. Smaller changes are for the browsers that have references of their own
const tolerance = { levels: 8, pixels: 300 };

/** The last version that passed. A new one comes with GitHub's runner, not with a change here. */
const knownSafari = 'Safari 27.2';

// It froze the page in one of four runs, and nobody knows why. So a freeze is only a warning here, and
// it comes last. Remove it from this list once the cause is known
const mayFreeze = ['webgpu/atmosphere'];

interface Recording {
  lines: string[];
  errors: string[];
  finished: boolean;
  saving: number;
  images: string[];
  hasGpuAdapter: boolean;
}

/** What is wrong with an example, and whether that fails the job. */
interface Result {
  build: string;
  problems: string[];
  fails: boolean;
}

async function waitUntil(isTrue: () => Promise<boolean>, seconds: number, what: string) {
  const end = Date.now() + seconds * 1000;
  while (Date.now() < end) {
    if (await isTrue()) {
      return;
    }
    await sleep(1000);
  }
  throw new NoAnswer(`${what} isn't ready after ${seconds} s`);
}

async function startDriver() {
  spawn('safaridriver', ['--port', driverPort], { stdio: 'inherit' });
  await waitUntil(() => isReady(driver), 30, 'safaridriver');
}

/** Waits until an example has ended, and returns what it recorded. */
async function waitForEnd(session: Session): Promise<Recording> {
  let recording: Recording | null = null;
  await waitUntil(async () => {
    recording = await session.run<Recording | null>(`
      const { recording } = window;
      return recording && { ...recording, images: recording.images.map(({ name }) => name) };`);
    return recording !== null && recording.saving === 0
      && (recording.finished || recording.errors.length > 0);
  }, secondsForExample, 'The example');
  return recording!;
}

/** Saves the images of an example, and returns what is wrong with them. */
async function compareImages(session: Session, build: string, names: string[]): Promise<string[]> {
  const folder = join(out, build);
  mkdirSync(folder, { recursive: true });
  const problems: string[] = [];
  const expected = new Set(readdirSync(join(references, build)));
  for (const [index, download] of names.entries()) {
    const name = download.replace(/^screenshot-/, '');
    const data = await session.run<string>('return window.recording.images[arguments[0]].data;', index);
    const image = Buffer.from(data, 'base64');
    writeFileSync(join(folder, name), image);
    if (!expected.delete(name)) {
      problems.push(`${name} has no reference`);
      continue;
    }
    const pixels = countDifferent(image, readFileSync(join(references, build, name)), tolerance.levels);
    if (pixels > tolerance.pixels) {
      problems.push(`${name} differs in ${pixels} pixels`);
    }
  }
  return [...problems, ...Array.from(expected, name => `${name} is missing`)];
}

async function runExample(build: string): Promise<Result> {
  const session = await Session.open(driver);
  try {
    await session.goTo(`${site}/?build=${build}&record`);
    const { lines, errors, images, hasGpuAdapter } = await waitForEnd(session);
    console.log(lines.join('\n'));
    if (build.startsWith('webgpu/') && !hasGpuAdapter) {
      // That is up to WebKit and GitHub, not to a change here
      return { build, problems: ['Safari has no WebGPU here'], fails: false };
    }
    const problems = errors.length > 0 ? errors : await compareImages(session, build, images);
    return { build, problems, fails: problems.length > 0 };
  } finally {
    await session.close().catch(error => console.log(String(error)));
  }
}

/** Runs an example, and once more if Safari doesn't start or the page freezes. */
async function runTwiceIfFrozen(build: string): Promise<Result> {
  let problem = '';
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      return await runExample(build);
    } catch (error) {
      if (!(error instanceof NoAnswer)) {
        throw error;
      }
      problem = error.message;
      console.log(`${build} froze: ${problem}`);
      // A frozen page keeps Safari from ending the session, and it takes only one
      spawnSync('killall', ['-KILL', 'Safari', 'safaridriver']);
      await startDriver();
    }
  }
  return { build, problems: [`froze twice: ${problem}`], fails: !mayFreeze.includes(build) };
}

function report(results: Result[], version: string) {
  const lines = [
    `# ${version}`,
    ...version.includes(knownSafari) ? [] : [`The last version that passed is ${knownSafari}.`],
    ...results.flatMap(({ build, problems, fails }) => [
      `- ${problems.length === 0 ? '✅' : fails ? '❌' : '⚠️'} ${build}`,
      ...problems.map(problem => `  - ${problem.split('\n')[0]}`),
    ]),
  ];
  console.log(lines.join('\n'));
  appendFileSync(process.env.GITHUB_STEP_SUMMARY ?? '/dev/null', `${lines.join('\n')}\n`);
  for (const { build, problems, fails } of results.filter(({ problems }) => problems.length > 0)) {
    console.log(`::${fails ? 'error' : 'warning'}::${build} in Safari: ${problems[0].split('\n')[0]}`);
  }
}

const builds = groups
  .filter(({ browsers }) => browsers.includes('safari'))
  .flatMap(({ api, examples }) => examples.map(example => `${api}/${example}`))
  .sort((one, other) => Number(mayFreeze.includes(one)) - Number(mayFreeze.includes(other)));
const version = spawnSync('safaridriver', ['--version'], { encoding: 'utf8' }).stdout.trim();
const server = spawn(process.execPath, [join(import.meta.dirname, '../server.mts'), '8010'], { stdio: 'inherit' });
const results: Result[] = [];
try {
  await startDriver();
  for (const build of builds) {
    results.push(await runTwiceIfFrozen(build));
  }
} finally {
  report(results, version);
  spawnSync('killall', ['safaridriver']);
  server.kill();
}
process.exitCode = results.some(({ fails }) => fails) ? 1 : 0;
