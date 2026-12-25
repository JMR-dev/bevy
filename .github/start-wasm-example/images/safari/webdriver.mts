// The few commands of WebDriver that `safari.mts` needs, see https://www.w3.org/TR/webdriver2/.

const second = 1000;

/** The browser took too long to answer, or lost the page. */
export class NoAnswer extends Error {}

async function send(method: string, url: string, body?: object, seconds = 35): Promise<any> {
  const command = `${method} ${new URL(url).pathname}`;
  const response = await fetch(url, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: body && JSON.stringify(body),
    signal: AbortSignal.timeout(seconds * second),
  }).catch(error => { throw new NoAnswer(`${command}: ${error}`); });
  const { value } = await response.json() as { value: any };
  if (!response.ok) {
    // The driver has limits of its own, so its errors can also mean that the browser is busy
    throw new NoAnswer(`${command}: ${value.error}, ${value.message}`);
  }
  return value;
}

/** Whether a driver answers at this address and accepts a session. */
export function isReady(driver: string): Promise<boolean> {
  return send('GET', `${driver}/status`, undefined, 5).then(({ ready }) => ready, () => false);
}

/** A window of Safari that the driver controls. */
export class Session {
  readonly #url: string;

  private constructor(url: string) {
    this.#url = url;
  }

  /** Starts Safari. */
  static async open(driver: string): Promise<Session> {
    const capabilities = { alwaysMatch: { browserName: 'safari' } };
    const { sessionId } = await send('POST', `${driver}/session`, { capabilities }, 60);
    return new Session(`${driver}/session/${sessionId}`);
  }

  async goTo(url: string): Promise<void> {
    await send('POST', `${this.#url}/url`, { url });
  }

  /** Runs the body of a function in the page, and returns what it returns. */
  run<T>(script: string, ...args: unknown[]): Promise<T> {
    return send('POST', `${this.#url}/execute/sync`, { script, args });
  }

  /** Ends Safari. */
  async close(): Promise<void> {
    await send('DELETE', this.#url, undefined, 15);
  }
}
