// Records in the page what an example does, since Safari's WebDriver shows neither the console nor
// downloads. `page.html` loads this before the example if its address has `record`.

import { sendEvent } from './events.js';
import { recordWebGpu } from './recorder-webgpu.js';

const recording = {
  lines: [],
  errors: [],
  /** Names, and the files in Base64. */
  images: [],
  /** How many images are still being read. */
  saving: 0,
  /** Tells an example that hangs from a browser that doesn't draw. */
  frames: 0,
  finished: false,
  /** The code of each WebGPU shader, its pipelines, and the browser's messages about it. */
  shaders: [],
};
window.recording = recording;

function note(kind, text) {
  const seconds = (performance.now() / 1000).toFixed(2);
  recording.lines.push(`${seconds} ${kind} ${text}`);
  sendEvent(`${kind} ${text.slice(0, 300)}`);
}

function noteError(kind, text) {
  note(kind, text);
  recording.errors.push(text);
}

/** Leaves out each `%c` in the first value, and the style that belongs to it. */
function textOf([first, ...rest]) {
  const parts = String(first).split('%c');
  return [parts.join(''), ...rest.slice(parts.length - 1)].map(String).join(' ');
}

for (const level of ['debug', 'info', 'log', 'warn', 'error']) {
  const original = console[level];
  console[level] = (...values) => {
    original.apply(console, values);
    const text = textOf(values);
    // Bevy logs everything with `console.log`, and the level is part of the text
    const isError = level === 'error' || /^ERROR\b/.test(text);
    (isError ? noteError : note)(level, text);
    recording.finished ||= text.includes('Test successful');
  };
}

function describe(error) {
  return error instanceof Error && error.stack ? `${error}\n${error.stack}` : String(error);
}

addEventListener('error', event => noteError('uncaught', describe(event.error ?? event.message)));
addEventListener('unhandledrejection', event => noteError('unhandled', describe(event.reason)));
// This event doesn't bubble
addEventListener('webglcontextlost', () => noteError('lost', 'The browser lost the WebGL context'), true);

// Bevy saves an image by clicking a link to a blob. Safari would ask whether to allow the download
const blobs = new Map();
const createObjectURL = URL.createObjectURL;
URL.createObjectURL = blob => {
  const url = createObjectURL.call(URL, blob);
  blobs.set(url, blob);
  return url;
};
const click = HTMLElement.prototype.click;
HTMLElement.prototype.click = function () {
  const blob = this instanceof HTMLAnchorElement && this.download ? blobs.get(this.href) : undefined;
  if (blob) {
    keepImage(this.download, blob);
  } else {
    click.call(this);
  }
};

function keepImage(name, blob) {
  const reader = new FileReader();
  recording.saving += 1;
  reader.onload = () => recording.images.push({ name, data: reader.result.split(',')[1] });
  reader.onerror = () => noteError('image', `Cannot read ${name}: ${reader.error}`);
  reader.onloadend = () => { recording.saving -= 1; };
  reader.readAsDataURL(blob);
}

// The ratio of the references, which WebDriver can't set. Without `devicePixelContentBoxSize`, `winit`
// multiplies the size of the canvas by it
Object.defineProperty(window, 'devicePixelRatio', { value: 0.5 });
delete ResizeObserverEntry.prototype.devicePixelContentBoxSize;

recording.shaders = recordWebGpu(noteError, new URLSearchParams(location.search));

let lastFrame = performance.now();
function countFrame() {
  recording.frames += 1;
  const now = performance.now();
  if (now - lastFrame > 250) {
    sendEvent(`frame ${recording.frames} came after ${((now - lastFrame) / 1000).toFixed(2)} s`);
  }
  lastFrame = now;
  requestAnimationFrame(countFrame);
}
requestAnimationFrame(countFrame);
