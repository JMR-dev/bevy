// Starts Android's emulator, and finds a way of drawing with which Android keeps running.
//
// Since version 16, Android aborts when it reads an image back, unless the emulator offers
// `ANDROID_EMU_read_color_buffer_dma`. That needs the emulator's feature `GLDirectMem`, which is off by
// default, and `-gpu software` didn't turn it on. Then the whole system restarts every few seconds.

import { spawn, type ChildProcess } from 'node:child_process';
import { openSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { waitUntil } from '../safari/example.mts';
import { need, outputOf } from './commands.mts';

const sdk = process.env.ANDROID_HOME ?? '';
export const adb = join(sdk, 'platform-tools/adb');

interface Attempt {
  /** A system image that the workflow has installed. */
  image: string;
  graphics: string[];
}

const attempts: Attempt[] = [
  // Others report that this works: https://github.com/unoplatform/uno/issues/25655
  { image: 'android-36', graphics: ['-gpu', 'swiftshader'] },
  { image: 'android-37.2', graphics: ['-gpu', 'software', '-feature', 'GLDirectMem'] },
  { image: 'android-37.2', graphics: ['-gpu', 'swiftshader'] },
  { image: 'android-36', graphics: ['-gpu', 'software', '-feature', 'GLDirectMem'] },
];
const secondsForAttempt = 180;
/** No new attempt starts later, so that there is time left for the browser. */
const secondsForAttempts = 420;

const options = '-verbose -no-window -no-audio -no-boot-anim -no-snapshot -no-metrics -memory 6144 -cores 4';

const askState = 'echo "boot=$(getprop sys.boot_completed) compositor=$(pidof surfaceflinger)";'
  + ' for name in activity package settings; do service check $name; done';

export function shell(command: string, seconds = 30): Promise<string> {
  return outputOf(adb, ['shell', command], seconds);
}

export class Emulator {
  readonly #folder: string;
  #process: ChildProcess | undefined;
  /** What happened with each attempt. */
  readonly history: string[] = [];

  constructor(folder: string) {
    this.#folder = folder;
  }

  async start() {
    const end = Date.now() + secondsForAttempts * 1000;
    for (const [index, attempt] of attempts.entries()) {
      if (Date.now() > end) {
        this.history.push('No time for more attempts');
        break;
      }
      const name = `phone-${index + 1}`;
      const title = `${name}, ${attempt.image} ${attempt.graphics.join(' ')}`;
      const start = Date.now();
      try {
        await this.#tryAttempt(name, attempt);
        this.history.push(`${title}: works after ${Math.round((Date.now() - start) / 1000)} s`);
        return;
      } catch (error) {
        const aborts = (await outputOf(adb, ['logcat', '-d', '-b', 'crash'])).match(/Abort message: .*/g);
        this.history.push(`${title}: ${error}. ${[...new Set(aborts)].join(', ')}`);
        await this.#saveLog(name);
        await this.#kill();
      }
    }
    throw new Error(`Android doesn't keep running:\n${this.history.join('\n')}`);
  }

  async #tryAttempt(name: string, { image, graphics }: Attempt) {
    const device = ['--package', `system-images;${image};google_apis;x86_64`, '--device', 'pixel_6'];
    await need(join(sdk, 'cmdline-tools/latest/bin/avdmanager'), ['create', 'avd', '--name', name, ...device], 60);
    const log = openSync(join(this.#folder, `${name}-emulator.log`), 'a');
    // In a group of its own, so that `#kill` also reaches what it starts
    this.#process = spawn(join(sdk, 'emulator/emulator'), ['-avd', name, ...options.split(' '), ...graphics], {
      stdio: ['ignore', log, log],
      detached: true,
    });
    await this.#waitUntilStable();
    // Reads an image back, which is what Android can fail at
    const answer = await shell('screencap -p /data/local/tmp/screen.png && echo saved');
    if (!answer.includes('saved')) {
      throw new Error(`Android can't take a screenshot: ${answer}`);
    }
  }

  /** `sys.boot_completed` alone isn't enough, since it stays when the system crashes and restarts. */
  async #waitUntilStable() {
    const compositors = new Set<string>();
    let timesReady = 0;
    let state = '';
    await waitUntil(async () => {
      if (this.#process?.exitCode !== null || this.#process.signalCode !== null) {
        throw new Error('The emulator ended');
      }
      state = await shell(askState);
      const compositor = state.match(/compositor=(\d+)/)?.[1];
      if (compositor && !compositors.has(compositor)) {
        compositors.add(compositor);
        timesReady = 0;
      }
      if (compositors.size > 2) {
        throw new Error("Android's surfaceflinger keeps crashing");
      }
      const isReady = compositor !== undefined && state.includes('boot=1 ')
        && state.match(/: found/g)?.length === 3;
      timesReady = isReady ? timesReady + 1 : 0;
      return timesReady >= 20;
    }, secondsForAttempt, 'Android').catch(error => { throw new Error(`${error}, last state: ${state}`); });
  }

  async #saveLog(name: string) {
    const log = await outputOf(adb, ['logcat', '-d', '-t', '20000'], 60);
    writeFileSync(join(this.#folder, `${name}-logcat.txt`), log);
  }

  async #kill() {
    const process_ = this.#process;
    if (process_?.pid === undefined || process_.exitCode !== null) {
      return;
    }
    process.kill(-process_.pid, 'SIGKILL');
    // The next one gets the same port, and `adb` has to notice that this one is gone
    await waitUntil(async () => (await outputOf(adb, ['get-state'])).startsWith('FAILED'), 20, 'The end of the emulator')
      .catch(error => this.history.push(String(error)));
  }

  async stop() {
    await this.#saveLog('last');
    await this.#kill();
  }
}
