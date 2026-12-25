// A trial: runs web examples in the browser of a phone that doesn't exist, and reports how far each gets.
//
//   node phone.mts <iphone|android>
//
// A build with `&native` keeps the phone's own pixel ratio, so its image has no reference.
// Everything goes to `target/phone`. Fails if any example does, unless the browser has no WebGPU for it.

import { spawn } from 'node:child_process';
import { appendFileSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { loadavg } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import {
  compareImages,
  saveImages,
  waitForEnd,
  waitUntil,
  type BrowserPage,
} from '../safari/example.mts';
import { AndroidPhone } from './android.mts';
import { IPhone } from './iphone.mts';

export interface Phone {
  /** Starts the phone, and waits until its browser can be controlled. */
  start(): Promise<void>;
  /** What the phone is, by name. */
  describe(): Promise<Record<string, string>>;
  /** Starts the browser. */
  open(): Promise<BrowserPage>;
  /** For when a page doesn't answer any more. */
  restartBrowser(): Promise<void>;
  /** Tries what there is to get WebGPU without a real GPU, and says what that was. */
  allowWebGpu(): Promise<string>;
  /** Opens a page without any control over the browser. */
  show(url: string): Promise<string>;
  /** Takes an image of the screen, which shows dialogs that the page doesn't. */
  capture(file: string): Promise<string>;
  /** What there is to know after a failure. */
  diagnose(): Promise<string>;
  stop(): Promise<void>;
}

const site = 'http://127.0.0.1:8010';
const out = join(import.meta.dirname, '../../../../target/phone');
const builds = [
  'webgl2/shader_material',
  'webgl2/shader_material&native',
  'webgl2/testbed_3d',
  'webgpu/storage_buffer',
  'webgpu/load_gltf',
];
const secondsForExample = 150;
/** For all, so that the job has time left to save the report. */
const deadline = Date.now() + 12 * 60 * 1000;

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

/** Adds a part to the report at once, so that a job that runs out of time still has it. */
function report(title: string, text: string) {
  console.log(`== ${title}\n${text}`);
  appendFileSync(join(out, 'report.md'), `## ${title}\n\n~~~~text\n${text}\n~~~~\n\n`);
}

/** Opens the browser, which gets a second chance. The first start can be slow. */
async function openTwice(phone: Phone): Promise<BrowserPage> {
  try {
    return await phone.open();
  } catch (error) {
    report('The browser failed to open once', `${error}\n${await phone.diagnose()}`);
    await phone.capture(join(out, 'not-opened.png'));
    await phone.restartBrowser();
    return phone.open();
  }
}

/** Shows what the browser can do if nothing can control it. The images are the only answer. */
async function showWithoutControl(phone: Phone) {
  const pages = { probe: '/phone/probe.html', example: '/?build=webgl2/shader_material&native' };
  for (const [name, path] of Object.entries(pages)) {
    const shown = await phone.show(`${site}${path}`);
    await sleep(30_000);
    const captured = await phone.capture(join(out, `without-control-${name}.png`));
    report(`${name}, without control`, `${shown}\n${captured}`);
  }
}

/** Reports what the browser offers for graphics, and returns whether that includes WebGPU. */
async function probe(phone: Phone, title: string): Promise<boolean> {
  const page = await openTwice(phone);
  try {
    await page.goTo(`${site}/phone/probe.html`);
    let answer: { webgpu: unknown } | null = null;
    await waitUntil(async () => {
      answer = await page.run('return window.probe ?? null;');
      return answer !== null;
    }, 60, 'The probe');
    report(title, JSON.stringify(answer, null, 2));
    return typeof answer!.webgpu === 'object';
  } finally {
    await phone.capture(join(out, `${title}.png`));
    await page.close();
  }
}

/** Does without Bevy what Bevy can fail at. Its failures are the phone's, and don't fail the job. */
async function tryLimits(phone: Phone) {
  const page = await phone.open();
  const ask = () => page.run<{ steps: string[]; finished: boolean } | null>('return window.limits ?? null;');
  let steps = ['nothing'];
  try {
    await page.goTo(`${site}/phone/limits.html`);
    await waitUntil(async () => {
      const limits = await ask();
      steps = limits?.steps ?? steps;
      return limits?.finished ?? false;
    }, 150, 'The page');
  } catch (error) {
    steps.push(String(error));
  } finally {
    report('limits, without Bevy', steps.join('\n'));
    await phone.capture(join(out, 'limits.png'));
    await page.close().catch(() => phone.restartBrowser());
  }
}

/** Runs an example, and returns what is wrong with it. */
async function runExample(phone: Phone, build: string): Promise<string[]> {
  const folder = join(out, build);
  mkdirSync(folder, { recursive: true });
  const page = await phone.open();
  try {
    await page.goTo(`${site}/?build=${build}&record`);
    const { lines, errors, images } = await waitForEnd(page, secondsForExample);
    writeFileSync(join(folder, 'log.txt'), lines.join('\n'));
    const names = await saveImages(page, folder, images);
    if (errors.length > 0) {
      return errors;
    }
    return build.includes('&') ? [] : compareImages(folder, build, names);
  } catch (error) {
    // If the page still answers, its log says how far it got
    const lines = await page.run<string[]>('return window.recording?.lines ?? ["nothing"];').catch(String);
    return [String(error), `The end of the log: ${[lines].flat().slice(-8).join('\n')}`];
  } finally {
    await phone.capture(join(folder, 'screen.png'));
    await page.close().catch(() => phone.restartBrowser());
  }
}

/** Returns whether the example is as it should be. */
async function tryExample(phone: Phone, build: string, hasWebGpu: boolean): Promise<boolean> {
  if (build.startsWith('webgpu/') && !hasWebGpu) {
    report(build, 'Not run: this browser has no WebGPU here');
    return true;
  }
  if (Date.now() > deadline) {
    report(build, 'Not run: no time left');
    return false;
  }
  const start = Date.now();
  const problems = await runExample(phone, build).catch(error => [String(error)]);
  const seconds = Math.round((Date.now() - start) / 1000);
  const load = `load ${loadavg()[0].toFixed(1)}`;
  report(build, [`${problems.length === 0 ? 'Fine' : 'FAILED'} after ${seconds} s, ${load}`, ...problems].join('\n'));
  return problems.length === 0;
}

async function runTrial(phone: Phone): Promise<boolean> {
  let step = 'start of the phone';
  try {
    await phone.start();
    step = 'description of the phone';
    for (const [name, text] of Object.entries(await phone.describe())) {
      report(name, text);
    }
    step = 'probe of the browser';
    let hasWebGpu = await probe(phone, 'browser');
    if (!hasWebGpu) {
      report('WebGPU without a real GPU', await phone.allowWebGpu());
      hasWebGpu = await probe(phone, 'browser, second try');
    }
    step = 'page without Bevy';
    await tryLimits(phone);
    step = 'examples';
    let isFine = true;
    for (const build of builds) {
      isFine = await tryExample(phone, build, hasWebGpu) && isFine;
    }
    return isFine;
  } catch (error) {
    report(`FAILED: ${step}`, String(error));
    report('screen', await phone.capture(join(out, 'failure.png')));
    report('What the phone says', await phone.diagnose());
    if (step === 'probe of the browser') {
      await showWithoutControl(phone);
    }
    return false;
  }
}

const phones: Record<string, new (folder: string) => Phone> = { iphone: IPhone, android: AndroidPhone };
const Kind = phones[process.argv[2]];
if (!Kind) {
  throw new Error(`Name one of ${Object.keys(phones).join(', ')}`);
}
const server = spawn(process.execPath, [join(import.meta.dirname, '../server.mts'), '8010'], { stdio: 'inherit' });
const phone = new Kind(out);
const isFine = await runTrial(phone);
await phone.stop();
server.kill();
// Node would wait for a driver or an emulator that is still there
process.exit(isFine ? 0 : 1);
