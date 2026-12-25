type Api = 'webgl2' | 'webgpu';
type Browser = 'chromium' | 'firefox' | 'webkit';

interface Renderer {
  /** Matches the name that a browser gives the renderer, unless it hides that. */
  name: RegExp;
  browsers: Browser[];
  /** Whether the browsers do without a display. */
  headless: boolean;
  /** What makes Chromium use this renderer. The other browsers do by themselves. */
  chromiumArgs: Record<Api, string[]>;
}

export const renderers: Record<string, Renderer> = {
  // As it is in Playwright's container image: Mesa's llvmpipe for WebGL2, which is much faster than
  // Chromium's own SwiftShader, and that for WebGPU, which has nothing else there. Without the
  // arguments, Chromium starts with llvmpipe, finds it on its blocklist, and changes to SwiftShader.
  // A page that is faster loses its WebGL context then
  software: {
    name: /llvmpipe/i,
    browsers: ['chromium', 'firefox', 'webkit'],
    // Firefox has no WebGL2 then
    headless: false,
    chromiumArgs: {
      webgl2: ['--use-angle=gl', '--ignore-gpu-blocklist'],
      webgpu: [
        '--enable-unsafe-webgpu',
        '--use-webgpu-adapter=swiftshader',
        '--enable-features=Vulkan',
        '--use-vulkan=swiftshader',
        '--use-angle=swiftshader',
        '--ignore-gpu-blocklist',
      ],
    },
  },
  nvidia: {
    name: /NVIDIA/i,
    browsers: ['chromium', 'firefox'],
    headless: true,
    chromiumArgs: {
      webgl2: ['--use-angle=gl-egl', '--ignore-gpu-blocklist'],
      webgpu: [
        '--enable-unsafe-webgpu',
        '--enable-features=Vulkan',
        '--use-angle=gl-egl',
        '--ignore-gpu-blocklist',
      ],
    },
  },
};

/** The name of the renderer to test, which `RENDERER` holds. */
export function currentRenderer(): string {
  const name = process.env.RENDERER ?? '';
  if (!(name in renderers)) {
    throw new Error(`Set RENDERER to one of ${Object.keys(renderers).join(', ')}`);
  }
  return name;
}
