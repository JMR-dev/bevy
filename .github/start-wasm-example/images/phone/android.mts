// A phone in Android's emulator, with the Chrome of its system image. The workflow installs the emulator
// and creates the phone. The emulator draws in software, since the runner has no graphics card.

import { spawn, type ChildProcess } from 'node:child_process';
import { openSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { waitUntil, type BrowserPage } from '../safari/example.mts';
import { need, outputOf } from './commands.mts';
import { DevToolsPage } from './devtools.mts';
import type { Phone } from './phone.mts';

const sdk = process.env.ANDROID_HOME ?? '';
const adb = join(sdk, 'platform-tools/adb');
const chrome = 'com.android.chrome';
const devToolsPort = 9222;

const basicFlags = ['--disable-fre', '--no-first-run', '--no-default-browser-check', '--remote-allow-origins=*'];
/** Chrome has a list of GPUs with WebGPU, and software isn't one. */
const webGpuFlags = ['--enable-unsafe-webgpu', '--ignore-gpu-blocklist'];

export class AndroidPhone implements Phone {
  readonly #folder: string;
  #emulator: ChildProcess | undefined;
  #flags = basicFlags;

  constructor(folder: string) {
    this.#folder = folder;
  }

  #shell(...command: string[]) {
    return outputOf(adb, ['shell', ...command]);
  }

  async start() {
    const log = openSync(join(this.#folder, 'emulator.log'), 'a');
    const options = '-no-window -no-audio -no-boot-anim -no-snapshot -no-metrics -memory 6144 -cores 4 -gpu software';
    this.#emulator = spawn(join(sdk, 'emulator/emulator'), ['-avd', 'phone', ...options.split(' ')], {
      stdio: ['ignore', log, log],
    });
    await waitUntil(async () => {
      if (this.#emulator?.exitCode !== null) {
        throw new Error('The emulator ended. See emulator.log');
      }
      return await this.#shell('getprop', 'sys.boot_completed') === '1';
    }, 420, 'Android');
    // A page gets no frames while the screen is off or locked
    await outputOf(adb, ['shell', 'svc', 'power', 'stayon', 'true']);
    await outputOf(adb, ['shell', 'wm', 'dismiss-keyguard']);
    // The phone reaches the server at its own address. Chrome only has WebGPU for that one without HTTPS
    await need(adb, ['reverse', 'tcp:8010', 'tcp:8010']);
    await need(adb, ['forward', `tcp:${devToolsPort}`, 'localabstract:chrome_devtools_remote']);
    // Chrome reads its flags from a file only while it is the app to debug
    await need(adb, ['shell', 'am', 'set-debug-app', '--persistent', chrome]);
    await outputOf(adb, ['shell', 'pm', 'grant', chrome, 'android.permission.POST_NOTIFICATIONS']);
  }

  async describe() {
    const chromeInfo = await this.#shell('dumpsys', 'package', chrome);
    const surfaces = await this.#shell('dumpsys', 'SurfaceFlinger');
    const vulkan = await this.#shell('cmd', 'gpu', 'vkjson');
    writeFileSync(join(this.#folder, 'vulkan.json'), vulkan);
    return {
      'Android': await this.#shell('getprop', 'ro.build.fingerprint'),
      'Chrome': chromeInfo.match(/versionName=.*/)?.[0] ?? chromeInfo.slice(0, 500),
      'OpenGL ES': surfaces.match(/GLES: .*/)?.[0] ?? 'not found',
      'Vulkan': vulkan.match(/"deviceName"\s*:\s*"[^"]*"/)?.[0] ?? vulkan.slice(0, 500),
      'screen': `${await this.#shell('wm', 'size')}, ${await this.#shell('wm', 'density')}`,
    };
  }

  async open(): Promise<BrowserPage> {
    await this.#shell('am', 'force-stop', chrome);
    await this.#shell(`echo 'chrome ${this.#flags.join(' ')}' > /data/local/tmp/chrome-command-line`);
    await need(adb, ['shell', 'am', 'start', '-W', '-n', `${chrome}/com.google.android.apps.chrome.Main`, '-d', 'about:blank'], 60);
    let page: BrowserPage | undefined;
    let problem = '';
    await waitUntil(async () => {
      page = await DevToolsPage.open(devToolsPort).catch(error => {
        problem = String(error);
        return undefined;
      });
      return page !== undefined;
    }, 60, 'Chrome').catch(error => { throw new Error(`${error}: ${problem}`); });
    return page!;
  }

  /** Each page gets a new Chrome anyway. */
  restartBrowser() {
    return Promise.resolve();
  }

  allowWebGpu() {
    this.#flags = [...basicFlags, ...webGpuFlags];
    return Promise.resolve(`Chrome starts with ${webGpuFlags.join(' ')} from now on`);
  }

  async capture(file: string) {
    await this.#shell('screencap', '-p', '/data/local/tmp/screen.png');
    return outputOf(adb, ['pull', '/data/local/tmp/screen.png', file]);
  }

  async stop() {
    writeFileSync(join(this.#folder, 'logcat.txt'), await outputOf(adb, ['logcat', '-d', '-t', '20000'], 60));
    await outputOf(adb, ['emu', 'kill']);
    this.#emulator?.kill();
  }
}
