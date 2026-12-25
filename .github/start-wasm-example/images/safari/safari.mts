// Runs the examples that `examples.json` names for Safari, and compares their images with those of
// Chromium on an NVIDIA GPU. Playwright can't control Safari. For GitHub's Macs only: it ends Safari by
// force. `build.sh` has to run before. The images go to `target/safari`.

import { spawn, spawnSync } from 'node:child_process';
import { appendFileSync } from 'node:fs';
import { join } from 'node:path';
import groups from '../examples.json' with { type: 'json' };
import { NoAnswer, compareImages, saveImages, waitForEnd, waitUntil } from './example.mts';
import { Session, isReady } from './webdriver.mts';

const site = 'http://127.0.0.1:8010';
const driverPort = '4445';
const driver = `http://localhost:${driverPort}`;
const out = join(import.meta.dirname, '../../../../target/safari');

/** The slowest took 35 seconds. */
const secondsForExample = 120;

/** The last version that passed. A new one comes with GitHub's runner, not with a change here. */
const knownSafari = 'Safari 27.2';

// It froze the page in one of four runs, and nobody knows why. So a freeze is only a warning here, and
// it comes last. Remove it from this list once the cause is known
const mayFreeze = ['webgpu/atmosphere'];

/** What is wrong with an example, and whether that fails the job. */
interface Result {
  build: string;
  problems: string[];
  fails: boolean;
}

async function startDriver() {
  spawn('safaridriver', ['--port', driverPort], { stdio: 'inherit' });
  await waitUntil(() => isReady(driver), 30, 'safaridriver');
}

async function runExample(build: string): Promise<Result> {
  const session = await Session.open(driver);
  try {
    await session.goTo(`${site}/?build=${build}&record`);
    const { lines, errors, images, hasGpuAdapter } = await waitForEnd(session, secondsForExample);
    console.log(lines.join('\n'));
    if (build.startsWith('webgpu/') && !hasGpuAdapter) {
      // That is up to WebKit and GitHub, not to a change here
      return { build, problems: ['Safari has no WebGPU here'], fails: false };
    }
    const folder = join(out, build);
    const names = await saveImages(session, folder, images);
    const problems = errors.length > 0 ? errors : compareImages(folder, build, names);
    return { build, problems, fails: problems.length > 0 };
  } finally {
    await session.close().catch(error => console.log(String(error)));
  }
}

/** Runs an example, and once more if Safari doesn't start or the page freezes. */
async function runTwiceIfFrozen(build: string): Promise<Result> {
  let problem = '';
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      return await runExample(build);
    } catch (error) {
      if (!(error instanceof NoAnswer)) {
        throw error;
      }
      problem = error.message;
      console.log(`${build} froze: ${problem}`);
      // A frozen page keeps Safari from ending the session, and it takes only one
      spawnSync('killall', ['-KILL', 'Safari', 'safaridriver']);
      await startDriver();
    }
  }
  return { build, problems: [`froze twice: ${problem}`], fails: !mayFreeze.includes(build) };
}

function report(results: Result[], version: string) {
  const lines = [
    `# ${version}`,
    ...version.includes(knownSafari) ? [] : [`The last version that passed is ${knownSafari}.`],
    ...results.flatMap(({ build, problems, fails }) => [
      `- ${problems.length === 0 ? '✅' : fails ? '❌' : '⚠️'} ${build}`,
      ...problems.map(problem => `  - ${problem.split('\n')[0]}`),
    ]),
  ];
  console.log(lines.join('\n'));
  appendFileSync(process.env.GITHUB_STEP_SUMMARY ?? '/dev/null', `${lines.join('\n')}\n`);
  for (const { build, problems, fails } of results.filter(({ problems }) => problems.length > 0)) {
    console.log(`::${fails ? 'error' : 'warning'}::${build} in Safari: ${problems[0].split('\n')[0]}`);
  }
}

const builds = groups
  .filter(({ browsers }) => browsers.includes('safari'))
  .flatMap(({ api, examples }) => examples.map(example => `${api}/${example}`))
  .sort((one, other) => Number(mayFreeze.includes(one)) - Number(mayFreeze.includes(other)));
const version = spawnSync('safaridriver', ['--version'], { encoding: 'utf8' }).stdout.trim();
const server = spawn(process.execPath, [join(import.meta.dirname, '../server.mts'), '8010'], { stdio: 'inherit' });
const results: Result[] = [];
try {
  await startDriver();
  for (const build of builds) {
    results.push(await runTwiceIfFrozen(build));
  }
} finally {
  report(results, version);
  spawnSync('killall', ['safaridriver']);
  server.kill();
}
process.exitCode = results.some(({ fails }) => fails) ? 1 : 0;
