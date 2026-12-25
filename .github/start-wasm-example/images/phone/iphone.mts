// An iPhone in Xcode's simulator, with its Safari. `safaridriver` controls it as it does the Mac's.

import { spawn, type ChildProcess } from 'node:child_process';
import { openSync, writeFileSync } from 'node:fs';
import { cpus, loadavg } from 'node:os';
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
  readonly #times: string[] = [];
  #driver: ChildProcess | undefined;
  #udid = '';
  #runtime = '';

  constructor(folder: string) {
    this.#folder = folder;
  }

  async start() {
    await this.#choose();
    // Before the simulator, whose first start keeps the Mac busy. The driver didn't answer in 30 s after it
    // Without it, the simulator can still show pages, and `restartBrowser` tries again
    await this.#measure('safaridriver', () => this.#startDriver())
      .catch(error => this.#times.push(String(error)));
    await this.#measure('boot', () => need('xcrun', ['simctl', 'boot', this.#udid], 120));
    // The first start of a simulator moves its data, which takes minutes
    await this.#measure('bootstatus', () => need('xcrun', ['simctl', 'bootstatus', this.#udid, '-b'], 300));
    await this.#measure('calm', () => this.#waitUntilCalm());
  }

  async #choose() {
    const list = await need('xcrun', ['simctl', 'list', 'devices', 'available', '--json'], 90);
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
  }

  /** Notes how long a step took, and how busy the Mac was after it. */
  async #measure(step: string, run: () => Promise<unknown>) {
    const start = Date.now();
    try {
      await run();
    } finally {
      const seconds = Math.round((Date.now() - start) / 1000);
      this.#times.push(`${step}: ${seconds} s, load ${loadavg()[0].toFixed(1)} on ${cpus().length} cores`);
    }
  }

  async #startDriver() {
    const log = openSync(join(this.#folder, 'safaridriver.log'), 'a');
    this.#driver = spawn('safaridriver', ['--port', driverPort, '--diagnose'], { stdio: ['ignore', log, log] });
    await waitUntil(() => isReady(driver), 120, 'safaridriver');
  }

  /** Goes on after a while in any case. */
  async #waitUntilCalm() {
    await waitUntil(() => Promise.resolve(loadavg()[0] < 2 * cpus().length), 240, 'The Mac')
      .catch(error => this.#times.push(String(error)));
  }

  async describe() {
    return {
      'simulator': `${model}, ${this.#runtime}`,
      'times': this.#times.join('\n'),
      'Xcode': await outputOf('xcodebuild', ['-version'], 90),
      'safaridriver': await outputOf('safaridriver', ['--version'], 90),
    };
  }

  open(): Promise<BrowserPage> {
    const where = {
      'platformName': 'iOS',
      'safari:useSimulator': true,
      'safari:deviceUDID': this.#udid,
    };
    return Session.open(driver, where, 150);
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

  show(url: string) {
    return outputOf('xcrun', ['simctl', 'openurl', this.#udid, url], 90);
  }

  capture(file: string) {
    return outputOf('xcrun', ['simctl', 'io', this.#udid, 'screenshot', file], 90);
  }

  async diagnose() {
    const { exitCode, signalCode } = this.#driver ?? {};
    const answers = [
      this.#times.join('\n'),
      `safaridriver ended with: ${exitCode ?? signalCode ?? 'still running'}`,
    ];
    const questions = [
      ['curl', '--silent', '--show-error', '--max-time', '10', `${driver}/status`],
      ['top', '-l', '1', '-n', '15', '-o', 'cpu', '-stats', 'pid,command,cpu,mem'],
    ];
    for (const [command, ...args] of questions) {
      answers.push(`$ ${command} ${args.join(' ')}\n${await outputOf(command, args, 60)}`);
    }
    await this.#saveSystemLogs();
    return answers.join('\n');
  }

  /** What the driver and the simulator's Safari tell the system, such as that control isn't allowed. */
  async #saveSystemLogs() {
    const options = ['show', '--last', '10m', '--style', 'compact', '--predicate'];
    const mac = 'process == "safaridriver"';
    const phone = 'process == "MobileSafari" OR process == "webinspectord"';
    const logs = {
      'mac-log.txt': await outputOf('log', [...options, mac], 60),
      'phone-log.txt': await outputOf('xcrun', ['simctl', 'spawn', this.#udid, 'log', ...options, phone], 60),
    };
    for (const [name, text] of Object.entries(logs)) {
      writeFileSync(join(this.#folder, name), text);
    }
  }

  async stop() {
    await outputOf('killall', ['safaridriver']);
    // The driver writes there with `--diagnose`
    const logs = join(process.env.HOME ?? '', 'Library/Logs/com.apple.WebDriver');
    await outputOf('cp', ['-R', logs, join(this.#folder, 'webdriver-logs')]);
  }
}
