// Runs examples in Safari on a Mac, and reports how far each one gets. `build.sh` has to run before.
//
//   node trial.mts [--driver <address>] [<build>[&<option>...]...]
//
// A build is a folder in `target/web-images`, such as `webgl2/tonemapping`. Without any, all examples
// run. `recorder-webgpu.js` has the options. With `--driver`, another WebDriver controls its browser,
// which works on every system.
// Everything goes to `target/safari-trial`. Fails if any example does.

import { spawn } from 'node:child_process';
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { basename, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { Browser, waitUntil } from './browser.mts';
import * as mac from './mac.mts';
import { Report, type Result } from './report.mts';
import { NoAnswer, type Session } from './webdriver.mts';

/** How far an example is, as `recorder.js` sees it. */
interface Progress {
  finished: boolean;
  saving: number;
  frames: number;
  errors: string[];
  images: string[];
}

const root = join(import.meta.dirname, '../../../..');
const builds = join(root, 'target/web-images');
const out = join(root, 'target/safari-trial');
const site = 'http://127.0.0.1:8010';

const second = 1000;
const exampleLimit = 120 * second;
/** For examples that are known to need more. */
const longerLimits: Record<string, number> = { 'webgpu/atmosphere': 220 * second };
/** For everything, so that the job has time left to save the report. */
const deadline = Date.now() + 15 * 60 * second;
/** How long an example can still finish after an error. Most don't. */
const graceAfterError = 10 * second;

const { values, positionals } = parseArgs({
  options: { driver: { type: 'string' } },
  allowPositionals: true,
});
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
/** What the pages reported while they ran, as `events.js` sent it to the server. */
const eventLog = join(out, 'events.log');
const report = new Report(out);
const browser = new Browser(report, out, values.driver);

/** All examples that `build.sh` built. */
function findBuilds(): string[] {
  return ['webgl2', 'webgpu'].flatMap(api => {
    const folder = join(builds, api);
    return existsSync(folder) ? readdirSync(folder).sort().map(name => `${api}/${name}`) : [];
  });
}

/** Reports what the browser offers for graphics, and returns whether that includes WebGPU. */
async function probe(name: string): Promise<boolean> {
  const session = await browser.open();
  try {
    await session.goTo(`${site}/safari/probe.html`);
    let answer: Record<string, unknown> | null = null;
    await waitUntil(async () => {
      answer = await session.run('return window.probe ?? null;');
      return answer !== null;
    }, 30);
    const result = { capabilities: session.capabilities, ...(answer ?? { probe: 'no answer' }) };
    report.addFact(name, JSON.stringify(result, null, 2));
    return typeof (result as { webgpu?: unknown }).webgpu === 'object';
  } catch (error) {
    report.addFact(name, `FAILED: ${error}`);
    return false;
  } finally {
    await browser.close(session);
  }
}

/** Asks an example for its progress, and returns undefined if it is too busy to answer. */
async function askProgress(session: Session) {
  try {
    return await progressOf(session);
  } catch (error) {
    if (error instanceof NoAnswer) {
      return undefined;
    }
    throw error;
  }
}

function progressOf(session: Session): Promise<Progress | null> {
  return session.run(`
    const recording = window.recording;
    if (!recording) { return null; }
    const { finished, saving, frames, errors, images } = recording;
    return { finished, saving, frames, errors, images: images.map(image => image.name) };`);
}

/** Waits until an example has ended or can't any more, and returns how it did. */
async function watch(session: Session, limit: number, name: string): Promise<string> {
  const end = Date.now() + limit;
  let endAfterError = Infinity;
  let last = 'the page never ran';
  let progress: Progress | null | undefined;
  let isInspected = false;
  while (Date.now() < Math.min(end, endAfterError)) {
    progress = await askProgress(session);
    if (progress?.finished && progress.saving === 0) {
      return progress.errors.length === 0 ? 'finished' : 'finished with errors';
    }
    if (progress) {
      last = `${progress.frames} frames and ${progress.images.length} images`;
    }
    if (progress === undefined && !isInspected) {
      isInspected = true;
      await browser.inspect(`${name}-first`);
    }
    if (progress?.errors.length) {
      endAfterError = Math.min(endAfterError, Date.now() + graceAfterError);
    }
    await sleep(second);
  }
  if (progress === undefined) {
    // If the same threads still do the same, they are stuck, not slow
    await browser.inspect(`${name}-last`);
    throw new Error(`The page doesn't answer. Before that: ${last}`);
  }
  return endAfterError < end ? 'failed' : `not finished after ${Math.round(limit / second)} s: ${last}`;
}

/** Writes the WebGPU shaders of an example to files, and the browser's messages about them. */
async function collectShaders(session: Session, folder: string) {
  const shaders = await session.run<{ pipelines: string[] }[]>(`
    return (window.recording?.shaders ?? [])
      .map(({ label, pipelines, messages }) => ({ label, pipelines, messages }));`);
  if (shaders.length === 0) {
    return;
  }
  mkdirSync(join(folder, 'shaders'));
  for (const [index, { pipelines: [pipeline = 'unused'] }] of shaders.entries()) {
    const code = await session.run<string>('return window.recording.shaders[arguments[0]].code;', index);
    const name = `${String(index).padStart(3, '0')}-${pipeline.replace(/[^\w.-]+/g, '_').slice(0, 80)}.wgsl`;
    writeFileSync(join(folder, 'shaders', name), code);
  }
  writeFileSync(join(folder, 'shaders.json'), JSON.stringify(shaders, null, 2));
}

/** Writes the images and the log of an example to its folder, and returns what the report needs. */
async function collect(session: Session, folder: string) {
  const progress = await progressOf(session);
  const lines = await session.run<string[]>('return window.recording?.lines ?? [];');
  writeFileSync(join(folder, 'log.txt'), lines.join('\n'));
  const images: string[] = [];
  for (const [index, download] of (progress?.images ?? []).entries()) {
    const data = await session.run<string>('return window.recording.images[arguments[0]].data;', index);
    const image = Buffer.from(data, 'base64');
    // As the references are called
    const name = basename(download).replace(/^screenshot-/, '');
    writeFileSync(join(folder, name), image);
    // The header of a PNG has its size
    images.push(`${name} (${image.readUInt32BE(16)}x${image.readUInt32BE(20)})`);
  }
  return { frames: progress?.frames ?? 0, errors: progress?.errors ?? [], lines: lines.slice(-25), images };
}

/** Writes the events since the last example to a file, and returns the end of them. */
function collectEvents(build: string, folder: string): string[] {
  const events = readFileSync(eventLog, 'utf8').split(`== ${build}\n`).at(-1) ?? '';
  writeFileSync(join(folder, 'events.txt'), events);
  return events.trimEnd().split('\n').slice(-40);
}

/** The options go into the page's address. */
async function runExample(build: string): Promise<Result> {
  const folder = join(out, build);
  mkdirSync(folder, { recursive: true });
  const nothing = { frames: 0, errors: [], lines: [], images: [] };
  const [example] = build.split('&');
  const limit = Math.min(longerLimits[example] ?? exampleLimit, deadline - Date.now());
  if (limit <= 0) {
    return { ...nothing, build, outcome: 'not run, no time left', succeeded: false, seconds: 0, events: [] };
  }
  appendFileSync(eventLog, `== ${build}\n`);
  const start = Date.now();
  const { outcome, ...found } = await observe(build, folder, limit)
    .catch(error => ({ ...nothing, outcome: 'lost the browser', errors: [String(error)] }));
  const seconds = Math.round((Date.now() - start) / second);
  const events = collectEvents(build, folder);
  return { ...found, build, outcome, succeeded: outcome === 'finished', seconds, events };
}

/** Opens an example, waits for its end, and collects what it leaves. */
async function observe(build: string, folder: string, limit: number) {
  const session = await browser.open();
  const name = build.replace('/', '-');
  try {
    // The recorder sees why a page doesn't load, so go on without an answer
    await session.goTo(`${site}/?build=${build}&record`)
      .catch(error => report.addFact(`${build}: loading the page`, `FAILED: ${error}`));
    const outcome = await watch(session, limit, name);
    if (outcome !== 'finished') {
      await browser.captureScreen(name);
    }
    writeFileSync(join(folder, 'window.png'), await session.screenshot());
    const found = await collect(session, folder);
    await collectShaders(session, folder);
    const isEmpty = outcome === 'finished' && found.images.length === 0;
    return { ...found, outcome: isEmpty ? 'finished without an image' : outcome };
  } catch (error) {
    await browser.captureScreen(name);
    throw error;
  } finally {
    await browser.close(session);
  }
}

async function prepareSafari() {
  for (const [name, answer] of Object.entries(await mac.describeMac())) {
    report.addFact(name, answer);
  }
  report.addFact('safaridriver --enable', await mac.enableDriver());
}

async function probeAll() {
  const hasWebGpu = await probe('graphics in the browser');
  if (browser.isSafari && !hasWebGpu) {
    report.addFact('WebKitAllowWebGPUOnVMs', await mac.allowWebGpuInVirtualMachine());
    await probe('graphics in the browser with WebKitAllowWebGPUOnVMs');
  }
}

async function runTrial(names: string[]) {
  const server = spawn(process.execPath, [join(import.meta.dirname, '../server.mts'), '8010'], {
    stdio: ['ignore', openSync(eventLog, 'a'), 'inherit'],
  });
  try {
    const serves = () => fetch(site).then(response => response.ok, () => false);
    if (!await waitUntil(serves, 15)) {
      throw new Error(`Nothing answers at ${site}`);
    }
    await browser.startDriver();
    await probeAll();
    for (const name of names) {
      report.addResult(await runExample(name));
    }
  } finally {
    browser.stopDriver();
    server.kill();
  }
}

const names = positionals.length > 0 ? positionals : findBuilds();
try {
  if (browser.isSafari) {
    await prepareSafari();
  }
  await runTrial(names);
} catch (error) {
  report.addFact('the trial stopped', `FAILED: ${error}`);
}
if (browser.isSafari) {
  report.addFact('logs of safaridriver', mac.copyDriverLogs(join(out, 'webdriver-logs')));
  report.addFact('errors of WebKit', await mac.saveWebKitErrors(join(out, 'webkit-errors.txt')));
}
const succeeded = report.results.filter(result => result.succeeded).length;
console.log(`${succeeded} of ${names.length} examples ran to their end`);
process.exitCode = names.length > 0 && succeeded === names.length ? 0 : 1;
