// Starts and ends the browser that the trial controls. If Safari doesn't end with its session, it takes
// no other one. Then it starts again, so that one example can't stop the others.

import type { ChildProcess } from 'node:child_process';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import * as mac from './mac.mts';
import type { Report } from './report.mts';
import { Session, isReady } from './webdriver.mts';

const second = 1000;
const driverPort = 4445;

/** Asks until the answer is yes, for a limited time. */
export async function waitUntil(isTrue: () => Promise<boolean>, seconds: number): Promise<boolean> {
  for (let attempt = 0; attempt < seconds; attempt++) {
    if (await isTrue()) {
      return true;
    }
    await sleep(second);
  }
  return false;
}

export class Browser {
  /** Whether this starts Safari and its driver. Another driver has to run already. */
  readonly isSafari: boolean;
  readonly #address: string;
  readonly #report: Report;
  readonly #folder: string;
  #driver: ChildProcess | undefined;

  constructor(report: Report, folder: string, address: string | undefined) {
    this.isSafari = address === undefined;
    this.#address = address ?? `http://localhost:${driverPort}`;
    this.#report = report;
    this.#folder = folder;
  }

  /** Starts the driver, and waits until it is ready. */
  async startDriver() {
    if (this.isSafari) {
      this.#driver = mac.startDriver(driverPort, join(this.#folder, 'safaridriver.log'));
    }
    if (!await waitUntil(() => isReady(this.#address), 30)) {
      throw new Error(`No driver is ready at ${this.#address}`);
    }
  }

  stopDriver() {
    this.#driver?.kill();
  }

  /** Starts the browser. Its first start on a new computer can take longer than the driver waits. */
  async open(): Promise<Session> {
    const attempts = 3;
    for (let attempt = 1; ; attempt++) {
      try {
        return await Session.open(this.#address);
      } catch (error) {
        this.#report.addFact(`start of the browser, attempt ${attempt} of ${attempts}`, `FAILED: ${error}`);
        await this.captureScreen(`no-session-${attempt}`);
        if (attempt === attempts) {
          throw error;
        }
        await this.#restart();
      }
    }
  }

  /** Ends the browser, by force if it doesn't answer. */
  async close(session: Session) {
    try {
      await session.close();
    } catch (error) {
      this.#report.addFact('end of the browser', `FAILED: ${error}`);
      await this.#restart();
    }
  }

  async #restart() {
    if (!this.isSafari) {
      return;
    }
    this.#report.addFact('end of Safari and its driver by force', await mac.killSafari());
    await this.startDriver();
  }

  /** Takes an image of the whole screen, which shows dialogs that the driver doesn't. */
  async captureScreen(name: string) {
    if (this.isSafari) {
      const file = join(this.#folder, `screen-${name}.png`);
      this.#report.addFact(`screen ${name}`, await mac.captureScreen(file));
    }
  }

  /** Finds out what the browser's processes are doing, for when the page doesn't answer. */
  async inspect(name: string) {
    if (this.isSafari) {
      this.#report.addFact(`processes ${name}`, await mac.inspectProcesses(this.#folder, name));
    }
  }
}
