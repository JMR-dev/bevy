// Serves the builds, the assets and the page that loads a build, to this computer only.

import { createReadStream, statSync } from 'node:fs';
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import { extname, join, normalize } from 'node:path';

const root = join(import.meta.dirname, '../../..');
const folders: Record<string, string> = {
  assets: join(root, 'assets'),
  builds: join(root, 'target/web-images'),
  safari: join(import.meta.dirname, 'safari'),
};
const types: Record<string, string> = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.wasm': 'application/wasm',
};

function fileFor(url: string) {
  const path = normalize(decodeURIComponent(new URL(url, 'http://localhost').pathname));
  if (path === '/') {
    return join(import.meta.dirname, 'page.html');
  }
  const [, folder, ...rest] = path.split('/');
  return folder in folders ? join(folders[folder], ...rest) : undefined;
}

/** Prints what `safari/events.js` reports. */
function printEvent(request: IncomingMessage, response: ServerResponse) {
  request.pipe(process.stdout, { end: false });
  request.on('end', () => {
    process.stdout.write('\n');
    response.writeHead(204).end();
  });
}

const server = createServer((request, response) => {
  if (request.method === 'POST' && request.url === '/events') {
    printEvent(request, response);
    return;
  }
  const file = fileFor(request.url ?? '/');
  if (file === undefined || !statSync(file, { throwIfNoEntry: false })?.isFile()) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { 'Content-Type': types[extname(file)] ?? 'application/octet-stream' });
  createReadStream(file).pipe(response);
});
server.listen(Number(process.argv[2]), '127.0.0.1');
