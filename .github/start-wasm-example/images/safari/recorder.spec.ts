// Checks in each browser that the recorder notices what an example does.

import { expect, test, type Page } from '@playwright/test';

/** Runs a script in a page that records, and returns the recording once `condition` holds. */
async function record(page: Page, script: string, condition: string) {
  await page.goto('/safari/probe.html');
  await page.addScriptTag({ url: '/safari/recorder.js', type: 'module' });
  await page.waitForFunction('window.recording');
  await page.addScriptTag({ content: script });
  await page.waitForFunction(condition);
  return page.evaluate('window.recording') as Promise<Record<string, any>>;
}

test('the recorder keeps the log and sees the end', async ({ page }) => {
  const recording = await record(
    page,
    `console.log('%cINFO%c app%c started', 'color: green', 'color: gray', 'color: black');
     console.log('Test successful');`,
    'window.recording.finished',
  );
  expect(recording.lines[0]).toMatch(/^\d+\.\d\d log INFO app started$/);
  expect(recording.errors).toEqual([]);
});

test('the recorder keeps errors of all kinds', async ({ page }) => {
  const recording = await record(
    page,
    `console.log('%cERROR%c app: from Bevy', '', '');
     console.error('panicked');
     Promise.reject(new Error('rejected'));
     setTimeout(() => { throw new Error('thrown'); });`,
    'window.recording.errors.length === 4',
  );
  const errors = recording.errors.join('\n');
  for (const error of ['ERROR app: from Bevy', 'panicked', 'rejected', 'thrown']) {
    expect(errors).toContain(error);
  }
  expect(recording.finished).toBe(false);
});

test('the recorder notices a lost context', async ({ page }) => {
  const recording = await record(
    page,
    `const gl = document.body.appendChild(document.createElement('canvas')).getContext('webgl2');
     gl.getExtension('WEBGL_lose_context').loseContext();`,
    'window.recording.errors.length > 0',
  );
  expect(recording.errors).toEqual(['The browser lost the WebGL context']);
});

test('the recorder keeps an image instead of downloading it', async ({ page }) => {
  const downloads: string[] = [];
  page.on('download', download => downloads.push(download.suggestedFilename()));
  // As `save_to_disk` in `bevy_render` does it
  const recording = await record(
    page,
    `const url = URL.createObjectURL(new Blob(['content']));
     const link = document.createElement('a');
     link.setAttribute('href', url);
     link.setAttribute('download', 'image.png');
     link.click();
     URL.revokeObjectURL(url);`,
    'window.recording.images.length > 0',
  );
  expect(recording.images).toEqual([{ name: 'image.png', data: btoa('content') }]);
  expect(recording.saving).toBe(0);
  expect(downloads).toEqual([]);
});

test('the recorder sets the pixel ratio of the references', async ({ page }) => {
  const recording = await record(page, 'console.log(devicePixelRatio);', 'window.recording.frames > 1');
  expect(recording.lines[0]).toMatch(/ log 0\.5$/);
});
