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
       device.createComputePipeline({ label: 'also wrong', layout: 'auto', compute: { module } });
     });`,
    'window.recording.errors.length === 2',
  );
  const errors = recording.errors.join('\n');
  expect(errors).toMatch(
    /Shader 1 "wrong" for also wrong \(compute\), line 2, column \d+: .*\n1: fn f\(\) {\n2: {3}oops;/);
  expect(errors).toContain('Pipeline "also wrong": validation');
  expect(recording.shaders.map((shader: any) => shader.label)).toEqual(['right', 'wrong']);
});

test('the recorder can inline textures in let', { tag: '@webgpu-chromium' }, async ({ page }) => {
  const code = `
    @group(0) @binding(0) var colors: texture_2d<f32>;
    @group(0) @binding(1) var normals: texture_2d<f32>;
    struct Size { texture: vec2<u32> }
    fn f(size: Size) -> vec2<u32> {
      if (true) {
        let texture = colors;
        return textureDimensions(texture) + size.texture;
      } else {
        let texture = normals;
        return textureDimensions(texture);
      }
      let texture = size.texture;
      return texture;
    }`;
  const recording = await record(
    page,
    `navigator.gpu.requestAdapter().then(adapter => adapter.requestDevice()).then(device =>
       device.createShaderModule({ code: ${JSON.stringify(code)} }).getCompilationInfo()
     ).then(() => console.log('Test successful'));`,
    'window.recording.finished',
    '?inline-lets',
  );
  expect(recording.errors).toEqual([]);
  const [shader] = recording.shaders;
  expect(shader.code).toContain('return textureDimensions(colors) + size.texture;');
  expect(shader.code).toContain('return textureDimensions(normals);');
  expect(shader.code).toContain('let texture = size.texture;\n      return texture;');
  expect(shader.code.split('\n')).toHaveLength(code.split('\n').length);
});

test('the recorder sets the pixel ratio of the references', async ({ page }) => {
  const recording = await record(page, 'console.log(devicePixelRatio);', 'window.recording.frames > 1');
  expect(recording.lines[0]).toMatch(/ log 0\.5$/);
});
