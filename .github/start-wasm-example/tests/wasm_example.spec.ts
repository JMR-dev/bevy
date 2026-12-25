import { test, expect, type ConsoleMessage, type Page } from '@playwright/test';

test.describe('Wasm example', () => {
  // The limit for the whole test is `timeout` in `playwright.config.ts`
  test('Wait for success', async ({ page }, testInfo) => {
    // Listen before the page loads, to miss nothing. The first error or success decides: once the
    // example has exited, the browser can still report errors about what it closed, such as audio
    const finished = new Promise<string[]>(resolve => {
      page.on('pageerror', error => resolve([String(error)]));
      page.on('console', message => {
        const text = message.text();
        console.log(text);
        if (isError(message)) {
          resolve([text]);
        } else if (text.includes('Test successful')) {
          resolve([]);
        }
      });
    });

    await page.goto('http://localhost:8000/');
    const errors = await finished;
    if (await hasLostContext(page)) {
      errors.unshift('The browser lost the WebGL context. An error below is likely a result of that');
    }
    expect(errors).toEqual([]);

    const prefix = process.env.SCREENSHOT_PREFIX ?? 'screenshot';
    await page.screenshot({ path: `${prefix}-${testInfo.project.name}.png`, fullPage: true });
  });

});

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
  return message.type() === 'error' && !isMissingMetaFile(message);
}

// Bevy asks for a `.meta` file next to each asset, which most assets don't have. Chromium reports that
function isMissingMetaFile(message: ConsoleMessage) {
  return message.text().startsWith('Failed to load resource: the server responded with a status of 404')
    && message.location().url.endsWith('.meta');
}
