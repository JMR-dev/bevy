// Runs commands for the phones. Nothing here throws: the report has to say what went wrong.

import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const run = promisify(execFile);

/** Runs a command, and returns its output or why it failed. */
export async function outputOf(command: string, args: string[], seconds = 30): Promise<string> {
  try {
    const { stdout, stderr } = await run(command, args, {
      timeout: seconds * 1000,
      maxBuffer: 64 * 1024 * 1024,
    });
    return `${stdout}${stderr}`.trim() || 'done';
  } catch (error) {
    return `FAILED: ${error}`;
  }
}

/** Like `outputOf`, for a command that the rest depends on. */
export async function need(command: string, args: string[], seconds = 30): Promise<string> {
  const output = await outputOf(command, args, seconds);
  if (output.startsWith('FAILED')) {
    throw new Error(output);
  }
  return output;
}
