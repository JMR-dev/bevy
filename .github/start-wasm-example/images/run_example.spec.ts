// Checks that misuse of WebGL fails an example, however a browser reports it. Without this, a new
// version of a browser could word it in another way, and the other tests would just stop noticing.

import { expect, test } from '@playwright/test';
import { runExample } from '../run_example';

/** A page that calls WebGL and then finishes like an example does. */
function pageThatRuns(calls: string) {
  const script = `
    const gl = document.body.appendChild(document.createElement('canvas')).getContext('webgl2');
    ${calls}
    gl.getError();
    setTimeout(() => console.log('Test successful'), 500);`;
  return `data:text/html,${encodeURIComponent(`<body><script>${script}</script></body>`)}`;
}

test('correct use of WebGL passes', async ({ page }) => {
  expect(await runExample(page, pageThatRuns('gl.clear(gl.COLOR_BUFFER_BIT);'))).toEqual([]);
});

// Browsers check some calls themselves, and leave others to the layer below, which Chromium quotes
const misuses = {
  'an unknown format': 'gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());'
    + 'gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, 0x80E1, gl.UNSIGNED_BYTE, null);',
  'a draw without a program': 'gl.drawArrays(gl.TRIANGLES, 0, 3);',
  'a copy from an incomplete framebuffer': `
    const depth = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, depth);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.DEPTH_COMPONENT32F, 4, 4);
    gl.bindFramebuffer(gl.FRAMEBUFFER, gl.createFramebuffer());
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, depth, 0);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, 4, 4);
    gl.copyTexSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 0, 0, 4, 4);`,
};
for (const [name, calls] of Object.entries(misuses)) {
  test(`misuse of WebGL fails: ${name}`, async ({ page }) => {
    expect(await runExample(page, pageThatRuns(calls))).toHaveLength(1);
  });
}
