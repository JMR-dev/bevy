import type { ConsoleMessage, Page } from '@playwright/test';

/**
 * Opens a page with an example, waits until the example has finished or fails, and returns the errors.
 * The only limit is the one for the whole test. Errors that match one of `known` don't count.
 */
export async function runExample(page: Page, url: string, known: RegExp[] = []): Promise<string[]> {
  // Listen before the page loads, to miss nothing. The first error or success decides: once the
  // example has exited, the browser can still report errors about what it closed, such as audio
  const finished = new Promise<string[]>(resolve => {
    page.on('pageerror', error => resolve([String(error)]));
    page.on('console', message => {
      const text = message.text();
      console.log(text);
      if (isError(message) && !known.some(error => error.test(text))) {
        resolve([text]);
      } else if (text.includes('Test successful')) {
        resolve([]);
      }
    });
  });

  await page.goto(url);
  const errors = await finished;
  if (await hasLostContext(page)) {
    errors.unshift('The browser lost the WebGL context. An error below is likely a result of that');
  }
  return errors;
}

// `getContext` returns the context that the example created, or null if that isn't one for WebGL 2
function hasLostContext(page: Page) {
  return page.evaluate(() => {
    const context = document.querySelector('canvas')?.getContext('webgl2');
    return context?.isContextLost() ?? false;
  });
}

function isError(message: ConsoleMessage) {
  // Bevy logs everything with `console.log`, and the level is part of the text. Chromium leaves in
  // the `%c` that stands for a color
  if (/^(%c)?ERROR\b/.test(message.text())) {
    return true;
  }
  // Chromium and Firefox only warn about misuse of WebGL. Chromium quotes the layer below as
  // `GL_INVALID_OPERATION`, and its own checks without `GL_`. Firefox names no error
  if (/\b(GL_)?INVALID_[A-Z]+|WebGL warning:/.test(message.text())) {
    return true;
  }
  return message.type() === 'error' && !isOptionalFile(message);
}

// Bevy asks for a `.meta` file next to each asset, and for a file for each import of a WESL shader, even
// if that names an item in a file. Many of those don't exist, which Chromium and WebKit report. If Bevy
// needs one, it says so itself or waits for it
function isOptionalFile(message: ConsoleMessage) {
  return message.text().startsWith('Failed to load resource: the server responded with a status of 404')
    && /\.(meta|wesl)$/.test(message.location().url);
}
