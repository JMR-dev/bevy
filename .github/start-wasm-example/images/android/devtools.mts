// A page in Chrome, over the DevTools protocol, see https://chromedevtools.github.io/devtools-protocol/.
// ChromeDriver would need the version of the Chrome in the emulator, which nobody chooses here.

import { NoAnswer, type BrowserPage } from '../safari/example.mts';

const secondsForAnswer = 35;

interface Answer {
  id?: number;
  result?: any;
  error?: { message: string };
}

export class DevToolsPage implements BrowserPage {
  readonly #socket: WebSocket;
  readonly #waiting = new Map<number, (answer: Answer) => void>();
  #lastId = 0;

  private constructor(socket: WebSocket) {
    this.#socket = socket;
    socket.addEventListener('message', ({ data }) => {
      const answer = JSON.parse(data) as Answer;
      // The other messages are events
      this.#waiting.get(answer.id ?? 0)?.(answer);
    });
  }

  /** Connects to the first page that a browser has open. */
  static async open(port: number): Promise<DevToolsPage> {
    const response = await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(5000) });
    const targets = await response.json() as { type: string; webSocketDebuggerUrl: string }[];
    const page = targets.find(({ type }) => type === 'page');
    if (!page) {
      throw new Error('Chrome has no page');
    }
    const socket = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
      socket.addEventListener('open', resolve);
      socket.addEventListener('error', () => reject(new Error('Chrome refused the connection')));
    });
    return new DevToolsPage(socket);
  }

  async #send(method: string, params: object): Promise<any> {
    const id = ++this.#lastId;
    const answer = await new Promise<Answer>((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new NoAnswer(`${method}: no answer in ${secondsForAnswer} s`)),
        secondsForAnswer * 1000,
      );
      this.#waiting.set(id, value => {
        clearTimeout(timer);
        resolve(value);
      });
      this.#socket.send(JSON.stringify({ id, method, params }));
    }).finally(() => this.#waiting.delete(id));
    if (answer.error) {
      throw new NoAnswer(`${method}: ${answer.error.message}`);
    }
    return answer.result;
  }

  async goTo(url: string) {
    const { errorText } = await this.#send('Page.navigate', { url });
    if (errorText) {
      throw new Error(`Chrome can't load the page: ${errorText}`);
    }
  }

  async run<T>(script: string, ...args: unknown[]): Promise<T> {
    const { result, exceptionDetails } = await this.#send('Runtime.evaluate', {
      expression: `(function () { ${script} }).apply(null, ${JSON.stringify(args)})`,
      returnByValue: true,
    });
    if (exceptionDetails) {
      throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    }
    return result.value ?? null;
  }

  close() {
    this.#socket.close();
    return Promise.resolve();
  }
}
