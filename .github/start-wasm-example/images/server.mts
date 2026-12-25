// Serves the builds, the assets and the page that loads a build, to this computer only.

import { createReadStream, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';

const root = join(import.meta.dirname, '../../..');
const folders: Record<string, string> = {
  assets: join(root, 'assets'),
  builds: join(root, 'target/web-images'),
  phone: join(import.meta.dirname, 'phone'),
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

const server = createServer((request, response) => {
  const file = fileFor(request.url ?? '/');
  if (file === undefined || !statSync(file, { throwIfNoEntry: false })?.isFile()) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { 'Content-Type': types[extname(file)] ?? 'application/octet-stream' });
  createReadStream(file).pipe(response);
});
server.listen(Number(process.argv[2]), '127.0.0.1');
