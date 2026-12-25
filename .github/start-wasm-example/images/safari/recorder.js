// Records in the page what an example does, since Safari's WebDriver shows neither the console nor
// downloads. `page.html` loads this before the example if its address has `record`.

const recording = {
  lines: [],
  errors: [],
  /** Names, and the files in Base64. */
  images: [],
  /** How many images are still being read. */
  saving: 0,
  finished: false,
  hasGpuAdapter: false,
};
window.recording = recording;

function noteError(text) {
  recording.lines.push(text);
  // Once an example has ended, the browser can still report errors about what it closed, such as audio
  if (!recording.finished) {
    recording.errors.push(text);
  }
}

/** Leaves out each `%c` in the first value, and the style that belongs to it. */
function textOf([first, ...rest]) {
  const parts = String(first).split('%c');
  return [parts.join(''), ...rest.slice(parts.length - 1)].map(String).join(' ');
}

for (const level of ['info', 'log', 'warn', 'error']) {
  console[level] = (...values) => {
    const text = textOf(values);
    // Bevy logs everything with `console.log`, and the level is part of the text
    if (level === 'error' || /^ERROR\b/.test(text)) {
      noteError(text);
    } else {
      recording.lines.push(text);
    }
    recording.finished ||= text.includes('Test successful');
  };
}

addEventListener('error', event => noteError(`Uncaught: ${event.message}`));
addEventListener('unhandledrejection', event => noteError(`Unhandled: ${event.reason}`));
// This event doesn't bubble
addEventListener('webglcontextlost', () => noteError('The browser lost the WebGL context'), true);

// The error that Bevy gets for a shader doesn't say what is wrong with it
const createShaderModule = globalThis.GPUDevice?.prototype.createShaderModule;
if (createShaderModule) {
  GPUDevice.prototype.createShaderModule = function (descriptor) {
    const module = createShaderModule.call(this, descriptor);
    module.getCompilationInfo().then(({ messages }) => {
      for (const { message, lineNum } of messages.filter(({ type }) => type === 'error')) {
        noteError(`Shader: ${message}: ${descriptor.code.split('\n')[lineNum - 1]?.trim()}`);
      }
    });
    return module;
  };
}
navigator.gpu?.requestAdapter().then(adapter => { recording.hasGpuAdapter = adapter !== null; });

// Bevy saves an image by clicking a link to a blob. Safari would ask whether to allow the download
const blobs = new Map();
const createObjectURL = URL.createObjectURL;
URL.createObjectURL = blob => {
  const url = createObjectURL.call(URL, blob);
  blobs.set(url, blob);
  return url;
};
HTMLAnchorElement.prototype.click = function () {
  const reader = new FileReader();
  recording.saving += 1;
  reader.onload = () => recording.images.push({ name: this.download, data: reader.result.split(',')[1] });
  reader.onerror = () => noteError(`Cannot read ${this.download}: ${reader.error}`);
  reader.onloadend = () => { recording.saving -= 1; };
  reader.readAsDataURL(blobs.get(this.href));
};

// The ratio of the references, which WebDriver can't set. Without `devicePixelContentBoxSize`, `winit`
// multiplies the size of the canvas by it
if (!new URLSearchParams(location.search).has('native')) {
  Object.defineProperty(window, 'devicePixelRatio', { value: 0.5 });
  delete ResizeObserverEntry.prototype.devicePixelContentBoxSize;
}
