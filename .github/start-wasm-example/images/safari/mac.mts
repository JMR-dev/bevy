// What the trial needs from macOS besides the browser. Nothing here throws: the report has to say
// what went wrong.

import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { cpSync, openSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

const run = promisify(execFile);

/** Runs a command, and returns its output or why it failed. */
async function outputOf(command: string, args: string[], seconds = 20): Promise<string> {
  try {
    const { stdout, stderr } = await run(command, args, { timeout: seconds * 1000 });
    return `${stdout}${stderr}`.trim() || 'done';
  } catch (error) {
    return `FAILED: ${error}`;
  }
}

/** What the computer is, by name. */
export async function describeMac(): Promise<Record<string, string>> {
  const safari = '/Applications/Safari.app/Contents/Info';
  return {
    'macOS': await outputOf('sw_vers', []),
    'Safari': await outputOf('defaults', ['read', safari, 'CFBundleShortVersionString']),
    'WebKit': await outputOf('defaults', ['read', safari, 'CFBundleVersion']),
    'safaridriver': await outputOf('safaridriver', ['--version']),
    'virtual machine (1 is yes)': await outputOf('sysctl', ['-n', 'kern.hv_vmm_present']),
    'graphics': await outputOf('system_profiler', ['SPDisplaysDataType'], 60),
    'Metal': await outputOf('swift', [join(import.meta.dirname, 'metal.swift')], 120),
  };
}

/** Allows WebDriver to control Safari. `--non-interactive` fails where `sudo` would ask for a password. */
export function enableDriver(): Promise<string> {
  return outputOf('sudo', ['--non-interactive', 'safaridriver', '--enable'], 30);
}

/** Starts Safari's driver, which writes what it says to a file. */
export function startDriver(port: number, log: string): ChildProcess {
  const file = openSync(log, 'w');
  const driver = spawn('safaridriver', ['--port', String(port), '--diagnose'], {
    stdio: ['ignore', file, file],
  });
  driver.on('error', error => console.error(`safaridriver: ${error}`));
  return driver;
}

/**
 * Lets WebKit use WebGPU in a virtual machine, where Safari 27 refuses it otherwise. See
 * `isPhysicalHardware` in `Source/WebGPU/WebGPU/HardwareCapabilities.mm` of WebKit. This changes a
 * setting of the user, so it only happens in CI.
 */
export async function allowWebGpuInVirtualMachine(): Promise<string> {
  if (!process.env.CI) {
    return 'not set, since this is not CI';
  }
  const setting = ['WebKitAllowWebGPUOnVMs', '-bool', 'true'];
  const everywhere = await outputOf('defaults', ['write', '-g', ...setting]);
  const gpuProcess = await outputOf('defaults', ['write', 'com.apple.WebKit.GPU', ...setting]);
  // WebKit asks for the setting once. This fails if Safari has ended with its session, which is fine
  const end = await outputOf('killall', ['Safari', 'com.apple.WebKit.GPU']);
  return `for all programs: ${everywhere}\nfor the GPU process: ${gpuProcess}\nend of Safari: ${end}`;
}

/** Takes an image of the whole screen, which shows dialogs that the driver doesn't. */
export function captureScreen(file: string): Promise<string> {
  return outputOf('screencapture', ['-x', file]);
}

/** Copies what `--diagnose` made the driver write. */
export function copyDriverLogs(folder: string): string {
  try {
    cpSync(join(homedir(), 'Library/Logs/com.apple.WebDriver'), folder, { recursive: true });
    return 'done';
  } catch (error) {
    return `FAILED: ${error}`;
  }
}
