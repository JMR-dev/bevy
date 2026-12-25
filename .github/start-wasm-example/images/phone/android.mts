// A phone in Android's emulator, with the Chrome of its system image. The workflow installs the emulator
// and the images. The emulator draws in software, since the runner has no graphics card.

import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { waitUntil, type BrowserPage } from '../safari/example.mts';
import { need, outputOf } from './commands.mts';
import { DevToolsPage } from './devtools.mts';
import { Emulator, adb, shell } from './emulator.mts';
import type { Phone } from './phone.mts';

const chrome = 'com.android.chrome';
const devToolsPort = 9222;
const flagsFile = '/data/local/tmp/chrome-command-line';

const basicFlags = ['--disable-fre', '--no-first-run', '--no-default-browser-check', '--remote-allow-origins=*'];
/** Chrome has a list of GPUs with WebGPU, and software isn't one. */
const webGpuFlags = ['--enable-unsafe-webgpu', '--ignore-gpu-blocklist'];

export class AndroidPhone implements Phone {
  readonly #folder: string;
  readonly #emulator: Emulator;
  #flags = basicFlags;

  constructor(folder: string) {
    this.#folder = folder;
    this.#emulator = new Emulator(folder);
  }

  async start() {
    await this.#emulator.start();
    // A page gets no frames while the screen is off or locked
    await shell('svc power stayon true');
    await shell('wm dismiss-keyguard');
    // The phone reaches the server at its own address. Chrome only has WebGPU for that one without HTTPS
    await need(adb, ['reverse', 'tcp:8010', 'tcp:8010']);
    await need(adb, ['forward', `tcp:${devToolsPort}`, 'localabstract:chrome_devtools_remote']);
    // Chrome reads its flags from a file only while it is the app to debug
    await need(adb, ['shell', 'am', 'set-debug-app', '--persistent', chrome]);
    await shell(`pm grant ${chrome} android.permission.POST_NOTIFICATIONS`);
  }

  async describe() {
    const chromeInfo = await shell(`dumpsys package ${chrome}`);
    const surfaces = await shell('dumpsys SurfaceFlinger');
    const vulkan = await shell('cmd gpu vkjson');
    writeFileSync(join(this.#folder, 'vulkan.json'), vulkan);
    return {
      'attempts': this.#emulator.history.join('\n'),
      'Android': await shell('getprop ro.build.fingerprint'),
      'Chrome': chromeInfo.match(/versionName=.*/)?.[0] ?? chromeInfo.slice(0, 500),
      'OpenGL ES': surfaces.match(/GLES: .*/)?.[0] ?? 'not found',
      'Vulkan': vulkan.match(/"deviceName"\s*:\s*"[^"]*"/)?.[0] ?? vulkan.slice(0, 500),
      'screen': `${await shell('wm size')}, ${await shell('wm density')}`,
    };
  }

  async open(): Promise<BrowserPage> {
    await shell(`am force-stop ${chrome}`);
    await shell(`echo 'chrome ${this.#flags.join(' ')}' > ${flagsFile}`);
    const started = await this.show('about:blank');
    let page: BrowserPage | undefined;
    let problem = '';
    await waitUntil(async () => {
      page = await DevToolsPage.open(devToolsPort).catch(error => {
        // The cause says whether nothing listens, or Chrome closed the connection
        problem = `${error}, ${error.cause ?? 'no cause'}`;
        return undefined;
      });
      return page !== undefined;
    }, 90, 'Chrome').catch(error => { throw new Error(`${error}: ${problem}\n${started}`); });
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

  show(url: string) {
    return shell(`am start -W -n ${chrome}/com.google.android.apps.chrome.Main -d '${url}'`, 90);
  }

  async capture(file: string) {
    const taken = await shell('screencap -p /data/local/tmp/screen.png');
    return `${taken}, ${await outputOf(adb, ['pull', '/data/local/tmp/screen.png', file])}`;
  }

  async diagnose() {
    const questions = [
      `pidof ${chrome}`,
      `cat ${flagsFile}`,
      'grep devtools /proc/net/unix',
      'dumpsys activity activities | grep -i resumedactivity',
      'dumpsys window | grep -i currentfocus',
      'logcat -d -b crash -t 60',
    ];
    const answers = [`forwarded: ${await outputOf(adb, ['forward', '--list'])}`];
    for (const question of questions) {
      answers.push(`$ ${question}\n${await shell(question)}`);
    }
    return answers.join('\n');
  }

  stop() {
    return this.#emulator.stop();
  }
}
