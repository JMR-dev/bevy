// Runs examples in Safari on a Mac, and reports how far each one gets. `build.sh` has to run before.
//
//   node trial.mts [--driver <address>] [<build>...]
//
// A build is a folder in `target/web-images`, such as `webgl2/tonemapping`. Without any, all examples
// run. With `--driver`, another WebDriver controls its browser, which works on every system.
// Everything goes to `target/safari-trial`. Fails if any example does.

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import * as mac from './mac.mts';
import { Report, type Result } from './report.mts';
import { NoAnswer, Session, isReady } from './webdriver.mts';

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
const driverPort = 4445;

const second = 1000;
const exampleLimit = 180 * second;
/** For everything, so that the job has time left to save the report. */
const deadline = Date.now() + 14 * 60 * second;
/** How long an example can still finish after an error. Most don't. */
const graceAfterError = 10 * second;

const { values, positionals } = parseArgs({
  options: { driver: { type: 'string' } },
  allowPositionals: true,
});
const isSafari = values.driver === undefined;
const driver = values.driver ?? `http://localhost:${driverPort}`;
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const report = new Report(out);

/** All examples that `build.sh` built. */
function findBuilds(): string[] {
  return ['webgl2', 'webgpu'].flatMap(api => {
    const folder = join(builds, api);
    return existsSync(folder) ? readdirSync(folder).sort().map(name => `${api}/${name}`) : [];
  });
}

/** Asks until the answer is yes, for a limited time. */
async function waitUntil(isTrue: () => Promise<boolean>, seconds: number): Promise<boolean> {
  for (let attempt = 0; attempt < seconds; attempt++) {
    if (await isTrue()) {
      return true;
    }
    await sleep(second);
  }
  return false;
}

/** Starts the browser. Its first start on a new computer can take longer than the driver waits. */
async function openSession(): Promise<Session> {
  const attempts = 3;
  for (let attempt = 1; ; attempt++) {
    try {
      return await Session.open(driver);
    } catch (error) {
      report.addFact(`start of the browser, attempt ${attempt} of ${attempts}`, `FAILED: ${error}`);
      await captureScreen(`no-session-${attempt}`);
      if (attempt === attempts) {
        throw error;
      }
      await sleep(5 * second);
    }
  }
}

async function captureScreen(name: string) {
  if (isSafari) {
    report.addFact(`screen ${name}`, await mac.captureScreen(join(out, `${name}.png`)));
  }
}

async function closeSession(session: Session) {
  await session.close().catch(error => report.addFact('end of the browser', `FAILED: ${error}`));
}

/** Reports what the browser offers for graphics, and returns whether that includes WebGPU. */
async function probe(name: string): Promise<boolean> {
  const session = await openSession();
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
    await closeSession(session);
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
async function watch(session: Session, limit: number): Promise<string> {
  const end = Date.now() + limit;
  let endAfterError = Infinity;
  let last = 'the page never ran';
  let progress: Progress | null | undefined;
  while (Date.now() < Math.min(end, endAfterError)) {
    progress = await askProgress(session);
    if (progress?.finished && progress.saving === 0) {
      return progress.errors.length === 0 ? 'finished' : 'finished with errors';
    }
    if (progress) {
      last = `${progress.frames} frames and ${progress.images.length} images`;
    }
    if (progress?.errors.length) {
      endAfterError = Math.min(endAfterError, Date.now() + graceAfterError);
    }
    await sleep(second);
  }
  if (progress === undefined) {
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

/** With `options`, which go into the page's address, the results have another name. */
async function runExample(example: string, options = ''): Promise<Result> {
  const build = `${example}${options}`;
  const folder = join(out, build);
  mkdirSync(folder, { recursive: true });
  const result = { build, succeeded: false, seconds: 0, frames: 0, errors: [], lines: [], images: [] };
  const limit = Math.min(exampleLimit, deadline - Date.now());
  if (limit <= 0) {
    return { ...result, outcome: 'not run, no time left' };
  }
  let session: Session;
  try {
    session = await openSession();
  } catch (error) {
    return { ...result, outcome: 'the browser did not start', errors: [String(error)] };
  }
  const start = Date.now();
  const secondsSoFar = () => Math.round((Date.now() - start) / second);
  try {
    // The recorder sees why a page doesn't load, so go on without an answer
    await session.goTo(`${site}/?build=${example}&record${options}`)
      .catch(error => report.addFact(`${build}: loading the page`, `FAILED: ${error}`));
    const outcome = await watch(session, limit);
    const seconds = secondsSoFar();
    if (outcome !== 'finished') {
      await captureScreen(build.replace('/', '-'));
    }
    writeFileSync(join(folder, 'window.png'), await session.screenshot());
    const found = await collect(session, folder);
    await collectShaders(session, folder);
    if (outcome === 'finished' && found.images.length === 0) {
      return { build, outcome: 'finished without an image', succeeded: false, seconds, ...found };
    }
    return { build, outcome, succeeded: outcome === 'finished', seconds, ...found };
  } catch (error) {
    await captureScreen(build.replace('/', '-'));
    return { ...result, outcome: 'lost the browser', seconds: secondsSoFar(), errors: [String(error)] };
  } finally {
    await closeSession(session);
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
  if (isSafari && !hasWebGpu) {
    report.addFact('WebKitAllowWebGPUOnVMs', await mac.allowWebGpuInVirtualMachine());
    await probe('graphics in the browser with WebKitAllowWebGPUOnVMs');
  }
}

async function runTrial(names: string[]) {
  const server = spawn(process.execPath, [join(import.meta.dirname, '../server.mts'), '8010'], {
    stdio: 'inherit',
  });
  const driverProcess = isSafari ? mac.startDriver(driverPort, join(out, 'safaridriver.log')) : undefined;
  try {
    const serves = () => fetch(site).then(response => response.ok, () => false);
    if (!await waitUntil(serves, 15)) {
      throw new Error(`Nothing answers at ${site}`);
    }
    if (!await waitUntil(() => isReady(driver), 30)) {
      throw new Error(`No driver is ready at ${driver}`);
    }
    await probeAll();
    for (const name of names) {
      const result = await runExample(name);
      report.addResult(result);
      if (name.startsWith('webgpu/') && !result.succeeded) {
        report.addResult(await runExample(name, '&inline-lets'));
      }
    }
  } finally {
    driverProcess?.kill();
    server.kill();
  }
}

const names = positionals.length > 0 ? positionals : findBuilds();
try {
  if (isSafari) {
    await prepareSafari();
  }
  await runTrial(names);
} catch (error) {
  report.addFact('the trial stopped', `FAILED: ${error}`);
}
if (isSafari) {
  report.addFact('logs of safaridriver', mac.copyDriverLogs(join(out, 'webdriver-logs')));
}
// Without the repeats
const succeeded = report.results
  .filter(({ build, succeeded }) => succeeded && names.includes(build)).length;
console.log(`${succeeded} of ${names.length} examples ran to their end`);
process.exitCode = names.length > 0 && succeeded === names.length ? 0 : 1;
