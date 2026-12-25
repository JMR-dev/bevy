// Checks in each browser that the recorder notices what an example does.

import { expect, test, type Page } from '@playwright/test';

/** Runs a script in a page that records, and returns the recording once `condition` holds. */
async function record(page: Page, script: string, condition: string, options = '') {
  await page.goto(`/safari/probe.html${options}`);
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

test('the recorder says why a shader is invalid', { tag: '@webgpu-chromium' }, async ({ page }) => {
  const recording = await record(
    page,
    `navigator.gpu.requestAdapter().then(adapter => adapter.requestDevice()).then(device => {
       device.createShaderModule({ label: 'right', code: '@compute @workgroup_size(1) fn main() {}' });
       const module = device.createShaderModule({ label: 'wrong', code: 'fn f() {\\n  oops;\\n}' });
       device.pushErrorScope('validation');
       device.createComputePipeline({ label: 'also wrong', layout: 'auto', compute: { module } });
     });`,
    'window.recording.errors.length > 0',
  );
  const errors = recording.errors.join('\n');
  expect(errors).toMatch(
    /Shader 1 "wrong" for also wrong \(compute\), line 2, column \d+: .*\n1: fn f\(\) {\n2: {3}oops;/);
  expect(recording.shaders.map((shader: any) => shader.label)).toEqual(['right', 'wrong']);
});

test('the server hears of everything as it happens', { tag: '@webgpu-chromium' }, async ({ page }) => {
  const events: string[] = [];
  page.on('request', request => {
    if (request.url().endsWith('/events')) {
      events.push(request.postData()?.replace(/^\d+\.\d\d /, '') ?? '');
    }
  });
  const recording = await record(
    page,
    `navigator.gpu.requestAdapter().then(adapter => adapter.requestDevice()).then(async device => {
       const module = device.createShaderModule({ code: '@compute @workgroup_size(1) fn main() {}' });
       device.createComputePipeline({ label: 'nothing', layout: 'auto', compute: { module } });
       const buffer = device.createBuffer({ label: 'data', size: 8, usage: 8, mappedAtCreation: true });
       buffer.getMappedRange();
       buffer.unmap();
       device.queue.submit([device.createCommandEncoder({}).finish({ label: 'work' })]);
       await device.queue.onSubmittedWorkDone();
       console.log('Test successful');
     });`,
    'window.recording.finished',
    '?paced&twice',
  );
  expect(recording.errors).toEqual([]);
  const seconds = String.raw`\d+\.\d\d s`;
  for (const event of [
    /^createComputePipeline "nothing" with shaders 0$/,
    new RegExp(`^createComputePipeline "nothing" took ${seconds}$`),
    /^submit 1 with "work"$/,
    new RegExp(`^submit 1 done after ${seconds}$`),
    /^log Test successful$/,
  ]) {
    expect(events).toContainEqual(expect.stringMatching(event));
  }
});

test('the server hears what a page waits for', { tag: '@webgpu-chromium' }, async ({ page }) => {
  const events: string[] = [];
  page.on('request', request => events.push(request.postData() ?? ''));
  await record(
    page,
    `navigator.gpu.requestAdapter().then(adapter => adapter.requestDevice()).then(device => {
       const module = device.createShaderModule({ code: '@compute @workgroup_size(1) fn main() {}' });
       device.createComputePipeline({ layout: 'auto', compute: { module } });
       device.createBuffer({ label: 'data', size: 8, usage: 8, mappedAtCreation: true }).getMappedRange();
       console.log('Test successful');
     });`,
    'window.recording.finished',
  );
  const text = events.join('\n');
  expect(text).toContain('getMappedRange for "data" starts to wait for 1 pipelines');
  expect(text).toMatch(/getMappedRange for "data" waited \d+\.\d\d s and got 8 bytes/);
});

test('the recorder sets the pixel ratio of the references', async ({ page }) => {
  const recording = await record(page, 'console.log(devicePixelRatio);', 'window.recording.frames > 1');
  expect(recording.lines[0]).toMatch(/ log 0\.5$/);
});
