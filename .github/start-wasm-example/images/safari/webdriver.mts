// The few commands of WebDriver that the trial needs, see https://www.w3.org/TR/webdriver2/.

const second = 1000;

/** The driver took too long to answer, for example because the page is busy. */
export class NoAnswer extends Error {}

/** Sends one command, and returns the value of the answer. An error that the driver reports throws. */
async function send(method: string, url: string, body?: object, limit = 35 * second): Promise<any> {
  const command = `${method} ${new URL(url).pathname}`;
  let status: number;
  let text: string;
  try {
    const response = await fetch(url, {
      method,
      headers: { 'Content-Type': 'application/json' },
      body: body && JSON.stringify(body),
      signal: AbortSignal.timeout(limit),
    });
    status = response.status;
    text = await response.text();
  } catch (error) {
    if (error instanceof Error && error.name === 'TimeoutError') {
      throw new NoAnswer(`${command}: no answer in ${limit / second} s`);
    }
    // `fetch` keeps the reason in the cause
    throw new Error(`${command}: ${error}, ${(error as Error).cause}`);
  }
  // The driver has limits of its own
  if (/"error"\s*:\s*"(script )?timeout"/.test(text)) {
    throw new NoAnswer(`${command}: ${text.slice(0, 2000)}`);
  }
  if (status !== 200) {
    throw new Error(`${command}: ${status} ${text.slice(0, 2000)}`);
  }
  return JSON.parse(text).value;
}

/** Whether a driver answers at this address and accepts a session. */
export async function isReady(driver: string): Promise<boolean> {
  const status = await send('GET', `${driver}/status`, undefined, 5 * second).catch(() => undefined);
  return status?.ready === true;
}

/** A window of the browser that the driver controls. */
export class Session {
  /** What the driver says about the browser. */
  readonly capabilities: Record<string, unknown>;
  readonly #url: string;

  private constructor(url: string, capabilities: Record<string, unknown>) {
    this.#url = url;
    this.capabilities = capabilities;
  }

  /** Starts the browser. */
  static async open(driver: string): Promise<Session> {
    const capabilities = { alwaysMatch: { browserName: 'safari' } };
    const value = await send('POST', `${driver}/session`, { capabilities }, 60 * second);
    const session = new Session(`${driver}/session/${value.sessionId}`, value.capabilities);
    await send('POST', `${session.#url}/timeouts`, { pageLoad: 30 * second, script: 30 * second });
    return session;
  }

  async goTo(url: string): Promise<void> {
    await send('POST', `${this.#url}/url`, { url });
  }

  /** Runs the body of a function in the page, and returns what it returns. */
  async run<T>(script: string, ...args: unknown[]): Promise<T> {
    return send('POST', `${this.#url}/execute/sync`, { script, args });
  }

  /** What the window shows, as a PNG. */
  async screenshot(): Promise<Buffer> {
    return Buffer.from(await send('GET', `${this.#url}/screenshot`), 'base64');
  }

  /** Closes the browser. */
  async close(): Promise<void> {
    await send('DELETE', this.#url, undefined, 15 * second);
  }
}
