// Checks in each browser that the recorder notices what an example does.

import { expect, test, type Page } from '@playwright/test';

/** Runs a script in a page that records, and returns the recording once `condition` holds. */
async function record(page: Page, script: string, condition: string) {
  // Any page from this server, which WebGPU needs
  await page.goto('/safari/recorder.js');
  await page.addScriptTag({ url: '/safari/recorder.js', type: 'module' });
  await page.waitForFunction('window.recording');
  await page.addScriptTag({ content: script });
  await page.waitForFunction(condition);
  return page.evaluate('window.recording') as Promise<Record<string, any>>;
}

test('the recorder keeps the log, and sees the end', async ({ page }) => {
  const recording = await record(
    page,
    `console.log('%cINFO%c ratio%c', 'color: green', 'color: gray', '', devicePixelRatio);
     console.log('Test successful');
     console.error('the audio is closed');`,
    'window.recording.lines.length === 3',
  );
  expect(recording.finished).toBe(true);
  expect(recording.lines).toEqual(['INFO ratio 0.5', 'Test successful', 'the audio is closed']);
  expect(recording.errors).toEqual([]);
});

test('the recorder keeps errors of all kinds', async ({ page }) => {
  const recording = await record(
    page,
    `console.log('%cERROR%c from Bevy', '', '');
     console.error('panicked');
     Promise.reject(new Error('rejected'));
     setTimeout(() => { throw new Error('thrown'); });
     document.body.appendChild(document.createElement('canvas')).getContext('webgl2')
       .getExtension('WEBGL_lose_context').loseContext();`,
    'window.recording.errors.length === 5',
  );
  const errors = recording.errors.join('\n');
  for (const error of ['ERROR from Bevy', 'panicked', 'rejected', 'thrown', 'lost the WebGL context']) {
    expect(errors).toContain(error);
  }
  expect(recording.finished).toBe(false);
});

test('the recorder says what is wrong with a shader', { tag: '@webgpu-chromium' }, async ({ page }) => {
  const recording = await record(
    page,
    `navigator.gpu.requestAdapter().then(adapter => adapter.requestDevice()).then(device =>
       device.createShaderModule({ code: 'fn f() {\\n  oops;\\n}' }));`,
    'window.recording.errors.length > 0',
  );
  expect(recording.errors[0]).toMatch(/^Shader: .+: oops;$/);
  expect(recording.hasGpuAdapter).toBe(true);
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
  expect(downloads).toEqual([]);
});
