// Runs examples with WebGL2 in Chrome on an emulated Android phone, and compares their images with those
// of Chromium on an NVIDIA GPU. For GitHub's runners: the workflow installs the emulator and creates the
// phone. `build.sh webgl2` has to run before. The images and logs go to `target/android`.

import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { mkdirSync, openSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { compareImages, followExample, report, waitUntil, type Result } from '../safari/example.mts';
import { DevToolsPage } from './devtools.mts';

const sdk = process.env.ANDROID_HOME ?? '';
const adb = join(sdk, 'platform-tools/adb');
const chrome = 'com.android.chrome';
const devToolsPort = 9222;
const site = 'http://127.0.0.1:8010';
const out = join(import.meta.dirname, '../../../../target/android');

const builds = ['webgl2/shader_material', 'webgl2/testbed_3d'];

/** `testbed_3d` had eight of its eleven scenes after 150 seconds. */
const secondsForExample = 480;

// The emulator draws edges with fewer steps than a GPU. SwiftShader in a desktop's Chromium does, too, and
// has 896 such pixels of 230,400 in the scene with the most lines
const mostPixels = 1200;

// Since version 16, Android aborts when it reads an image back, unless the emulator has `GLDirectMem`.
// `-gpu swiftshader` turns that on by itself, but refuses Bevy's shaders: it counts what is in uniform
// blocks toward `MAX_VERTEX_UNIFORM_VECTORS`, unlike OpenGL ES
const graphics = ['-gpu', 'swangle', '-feature', 'GLDirectMem'];

/** Runs `adb`, and returns its output. */
async function runAdb(args: string[], seconds = 30): Promise<string> {
  const options = { timeout: seconds * 1000, maxBuffer: 64 * 1024 * 1024 };
  return (await promisify(execFile)(adb, args, options)).stdout.trim();
}

const shell = (command: string, seconds?: number) => runAdb(['shell', command], seconds);

/** Something that only helps to find a cause, so it may fail. */
async function tryTo(what: string, run: () => Promise<unknown>) {
  await run().catch(error => console.log(`${what} failed: ${error}`));
}

function startEmulator(): ChildProcess {
  const log = openSync(join(out, 'emulator.log'), 'a');
  const options = '-no-window -no-audio -no-boot-anim -no-snapshot -no-metrics -memory 6144 -cores 4';
  return spawn(join(sdk, 'emulator/emulator'), ['-avd', 'phone', ...options.split(' '), ...graphics], {
    stdio: ['ignore', log, log],
    // A group of its own, to end it together with what it starts
    detached: true,
  });
}

/** `sys.boot_completed` alone isn't enough, since it stays if the system crashes and restarts. */
async function waitForAndroid(emulator: ChildProcess) {
  let lastState = '';
  let timesReady = 0;
  await waitUntil(async () => {
    if (emulator.exitCode !== null || emulator.signalCode !== null) {
      throw new Error('The emulator ended. See emulator.log');
    }
    const state = await shell('echo "boot=$(getprop sys.boot_completed) surfaceflinger=$(pidof surfaceflinger)";'
      + ' for name in activity package; do service check $name; done').catch(String);
    const isReady = /^boot=1 surfaceflinger=\d/.test(state) && state.match(/: found/g)?.length === 2;
    timesReady = isReady && state === lastState ? timesReady + 1 : 0;
    lastState = state;
    return timesReady >= 15;
  }, 300, 'Android').catch(error => { throw new Error(`${error}. Its last state: ${lastState}`); });
}

async function prepareChrome() {
  // A page gets no frames while the screen is off or locked
  await shell('svc power stayon true');
  await shell('wm dismiss-keyguard');
  await runAdb(['reverse', 'tcp:8010', 'tcp:8010']);
  await runAdb(['forward', `tcp:${devToolsPort}`, 'localabstract:chrome_devtools_remote']);
  // Chrome reads its flags from this file only while it is the app to debug
  await shell(`am set-debug-app --persistent ${chrome}`);
  const flags = '--disable-fre --no-first-run --no-default-browser-check --remote-allow-origins=*';
  await shell(`echo 'chrome ${flags}' > /data/local/tmp/chrome-command-line`);
  await shell(`pm grant ${chrome} android.permission.POST_NOTIFICATIONS`);
}

/** Starts Chrome again with an empty page. */
async function openPage(): Promise<DevToolsPage> {
  await shell(`am force-stop ${chrome}`);
  await shell(`am start -W -n ${chrome}/com.google.android.apps.chrome.Main -d about:blank`, 90);
  let page: DevToolsPage | undefined;
  let problem = '';
  await waitUntil(async () => {
    page = await DevToolsPage.open(devToolsPort).catch(error => {
      problem = String(error);
      return undefined;
    });
    return page !== undefined;
  }, 90, 'Chrome').catch(error => { throw new Error(`${error}: ${problem}`); });
  return page!;
}

async function saveScreen(file: string) {
  await shell('screencap -p /data/local/tmp/screen.png');
  await runAdb(['pull', '/data/local/tmp/screen.png', file]);
}

async function runExample(build: string): Promise<Result> {
  const folder = join(out, build);
  let problems: string[];
  try {
    const page = await openPage();
    await page.goTo(`${site}/?build=${build}&record`);
    const { lines, errors, images } = await followExample(page, folder, secondsForExample);
    console.log(lines.join('\n'));
    problems = errors.length > 0 ? errors : compareImages(folder, build, images, mostPixels);
    await page.close();
  } catch (error) {
    problems = [String(error)];
    // Outside of `folder`, which only has images of the example
    await tryTo('The screenshot', () => saveScreen(join(out, `${build.replace('/', '-')}-screen.png`)));
  }
  return { build, problems, fails: problems.length > 0 };
}

/** Which versions this ran with. They come with the system image, not with a change here. */
async function describe(): Promise<string> {
  const info = await shell(`dumpsys package ${chrome}`);
  const version = info.match(/versionName=(\S+)/)?.[1] ?? 'of an unknown version';
  return `# Chrome ${version} on Android ${await shell('getprop ro.build.version.release')}`;
}

async function runAll(emulator: ChildProcess): Promise<Result[]> {
  await waitForAndroid(emulator);
  await prepareChrome();
  const heading = [await describe()];
  const results: Result[] = [];
  for (const build of builds) {
    results.push(await runExample(build));
  }
  report(heading, results, 'Chrome on Android');
  return results;
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const server = spawn(process.execPath, [join(import.meta.dirname, '../server.mts'), '8010'], { stdio: 'inherit' });
const emulator = startEmulator();
let isFine = false;
try {
  isFine = (await runAll(emulator)).every(({ fails }) => !fails);
} catch (error) {
  console.log(`::error::Android: ${error}`);
  await tryTo('The screenshot', () => saveScreen(join(out, 'screen.png')));
}
await tryTo('The log of Android', async () =>
  writeFileSync(join(out, 'logcat.txt'), await runAdb(['logcat', '-d', '-t', '20000'], 60)));
server.kill();
await tryTo('The end of the emulator', async () => process.kill(-emulator.pid!, 'SIGKILL'));
// Node would wait for an emulator that is still there
process.exit(isFine ? 0 : 1);
