// An iPhone in Xcode's simulator, with its Safari. `safaridriver` controls it as it does the Mac's.

import { spawn } from 'node:child_process';
import { openSync } from 'node:fs';
import { join } from 'node:path';
import { waitUntil, type BrowserPage } from '../safari/example.mts';
import { Session, isReady } from '../safari/webdriver.mts';
import { need, outputOf } from './commands.mts';
import type { Phone } from './phone.mts';

const driverPort = '4445';
const driver = `http://localhost:${driverPort}`;
const model = 'iPhone 17';

interface Simulator {
  name: string;
  udid: string;
}

export class IPhone implements Phone {
  readonly #folder: string;
  #udid = '';
  #runtime = '';

  constructor(folder: string) {
    this.#folder = folder;
  }

  async start() {
    const list = await need('xcrun', ['simctl', 'list', 'devices', 'available', '--json']);
    const { devices } = JSON.parse(list) as { devices: Record<string, Simulator[]> };
    // Such as com.apple.CoreSimulator.SimRuntime.iOS-26-5. The newest comes last
    const runtimes = Object.keys(devices)
      .filter(name => name.includes('.iOS-') && devices[name].some(({ name }) => name === model))
      .sort((one, other) => one.localeCompare(other, 'en', { numeric: true }));
    this.#runtime = runtimes.at(-1) ?? '';
    const simulator = devices[this.#runtime]?.find(({ name }) => name === model);
    if (!simulator) {
      throw new Error(`There is no ${model} in ${Object.keys(devices).join(', ')}`);
    }
    this.#udid = simulator.udid;
    await need('xcrun', ['simctl', 'boot', this.#udid], 120);
    // The first start of a simulator moves its data, which takes minutes
    await need('xcrun', ['simctl', 'bootstatus', this.#udid, '-b'], 420);
    await this.#startDriver();
  }

  async #startDriver() {
    const log = openSync(join(this.#folder, 'safaridriver.log'), 'a');
    spawn('safaridriver', ['--port', driverPort, '--diagnose'], { stdio: ['ignore', log, log] });
    await waitUntil(() => isReady(driver), 30, 'safaridriver');
  }

  async describe() {
    return {
      'simulator': `${model}, ${this.#runtime}`,
      'Xcode': await outputOf('xcodebuild', ['-version']),
      'safaridriver': await outputOf('safaridriver', ['--version']),
    };
  }

  open(): Promise<BrowserPage> {
    const where = {
      'platformName': 'iOS',
      'safari:useSimulator': true,
      'safari:deviceUDID': this.#udid,
    };
    return Session.open(driver, where, 120);
  }

  async restartBrowser() {
    await outputOf('killall', ['-KILL', 'safaridriver']);
    await outputOf('xcrun', ['simctl', 'terminate', this.#udid, 'com.apple.mobilesafari']);
    await this.#startDriver();
  }

  /** WebKit has WebGPU switched off in simulators, in all versions that GitHub's runners have. */
  allowWebGpu() {
    return Promise.resolve('WebKit has no setting for that in simulators');
  }

  capture(file: string) {
    return outputOf('xcrun', ['simctl', 'io', this.#udid, 'screenshot', file]);
  }

  async stop() {
    await outputOf('killall', ['safaridriver']);
    // The driver writes there with `--diagnose`
    const logs = join(process.env.HOME ?? '', 'Library/Logs/com.apple.WebDriver');
    await outputOf('cp', ['-R', logs, join(this.#folder, 'webdriver-logs')]);
  }
}
