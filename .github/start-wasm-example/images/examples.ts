import groups from './examples.json';
import { renderers } from './renderers';

/** An example in one browser. */
export interface Case {
  api: string;
  browser: string;
  example: string;
}

/** Everything in `examples.json` that this renderer has the browser for. */
export function casesFor(renderer: string): Case[] {
  const available: string[] = renderers[renderer].browsers;
  return groups.flatMap(({ api, browsers, examples }) =>
    browsers
      .filter(browser => available.includes(browser))
      .flatMap(browser => examples.map(example => ({ api, browser, example }))));
}

/** The name of the Playwright project that runs a case. */
export function projectOf({ api, browser }: Pick<Case, 'api' | 'browser'>): string {
  return `${api}-${browser}`;
}
