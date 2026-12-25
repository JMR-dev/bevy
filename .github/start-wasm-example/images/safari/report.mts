// Writes down what the trial has found. It does so after each step, so that a job that runs out of
// time still has all but the last one.

import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

/** What became of an example. */
export interface Result {
  build: string;
  outcome: string;
  succeeded: boolean;
  seconds: number;
  /** How many frames the browser drew. */
  frames: number;
  errors: string[];
  /** The end of the log. */
  lines: string[];
  /** The name and size of each image. */
  images: string[];
  /** The last things that the page reported while it ran. */
  events: string[];
}

export class Report {
  /** What the computer, the browser and the driver say, by the name of the question. */
  readonly facts: [string, string][] = [];
  readonly results: Result[] = [];
  readonly #folder: string;

  constructor(folder: string) {
    this.#folder = folder;
  }

  addFact(name: string, answer: string) {
    this.facts.push([name, answer]);
    console.log(`== ${name}\n${answer}`);
    this.#write();
  }

  addResult(result: Result) {
    this.results.push(result);
    console.log(`== ${result.build}: ${result.outcome}\n${result.errors.join('\n')}`);
    this.#write();
  }

  #write() {
    const parts = [
      '# Bevy in Safari',
      table(this.results),
      '## Facts',
      ...this.facts.map(([name, answer]) => `### ${name}\n\n${block(answer)}`),
      ...this.results.map(details),
    ];
    writeFileSync(join(this.#folder, 'report.md'), `${parts.join('\n\n')}\n`);
  }
}

function table(results: Result[]) {
  if (results.length === 0) {
    return 'No example has run.';
  }
  const rows = results.map(({ build, outcome, seconds, frames, errors, images }) =>
    `| ${[build, outcome, seconds, frames, errors.length, images.length].join(' | ')} |`);
  return [
    '| Example | Outcome | Seconds | Frames | Errors | Images |',
    '| --- | --- | --- | --- | --- | --- |',
    ...rows,
  ].join('\n');
}

function details({ build, errors, images, lines, events }: Result) {
  return [
    `## ${build}`,
    `Images: ${images.join(', ') || 'none'}`,
    `Errors:\n\n${block(errors.join('\n') || 'none')}`,
    `The end of the log:\n\n${block(lines.join('\n') || 'nothing')}`,
    `The last events:\n\n${block(events.join('\n') || 'none')}`,
  ].join('\n\n');
}

function block(text: string) {
  return `~~~~text\n${text}\n~~~~`;
}
