import { defineConfig, type Project } from '@playwright/test';
import { casesFor, projectOf, type Case } from './examples';
import { currentRenderer, renderers } from './renderers';

const port = 8010;
const renderer = currentRenderer();

// Half a pixel for each pixel of the page. Bevy lays out 1280x720, and the images have a quarter of
// the pixels, which keeps the references small and software rendering fast
const pixelRatio = 0.5;

function project({ api, browser }: Case): Project {
  // Chromium and Firefox tell Bevy the size of the canvas in pixels of the screen, which
  // `deviceScaleFactor` doesn't change. WebKit has no such option, and goes by `deviceScaleFactor`
  const launchOptions = {
    chromium: {
      // Without a window, Playwright's default is a smaller Chromium that has no GPU
      channel: 'chromium',
      args: [
        ...renderers[renderer].chromiumArgs[api],
        `--force-device-scale-factor=${pixelRatio}`,
      ],
    },
    firefox: {
      firefoxUserPrefs: {
        'layout.css.devPixelsPerPx': String(pixelRatio),
        // Without a limit, so that a known warning can't hide others
        'webgl.max-warnings-per-context': -1,
      },
    },
    webkit: {},
  }[browser];
  const name = projectOf({ api, browser });
  return {
    name,
    // The tests for this project. Those without a tag only have to run once in each browser
    grep: new RegExp(api === 'webgl2' ? `@${name}\\b|^[^@]*$` : `@${name}\\b`),
    use: { browserName: browser as 'chromium' | 'firefox' | 'webkit', launchOptions },
  };
}

const projects = new Map(casesFor(renderer).map(testCase => [projectOf(testCase), project(testCase)]));

export default defineConfig({
  testDir: '.',
  outputDir: '../test-results/images',
  // For all scenes of a testbed. `ready_timeout` in the configs is the limit for one of them
  timeout: 1_200_000,
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: 0,
  // Software rendering uses all processors for one browser already
  workers: 1,
  reporter: 'list',
  // Only `--update-snapshots` writes references
  updateSnapshots: 'none',
  snapshotPathTemplate: '{testDir}/references/{arg}{ext}',
  expect: {
    // Repeated runs differ by one of 256 levels, in up to 18 pixels. The threshold lets one level of
    // gray pass, or three of blue, which counts less
    toMatchSnapshot: { threshold: 0.004, maxDiffPixels: 20 },
  },
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    viewport: { width: 1280, height: 720 },
    deviceScaleFactor: pixelRatio,
    headless: renderers[renderer].headless,
  },
  projects: [...projects.values()],
  webServer: {
    command: `node server.mts ${port}`,
    url: `http://127.0.0.1:${port}`,
  },
});
