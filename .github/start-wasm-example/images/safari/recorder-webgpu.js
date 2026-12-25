// Records the shaders and pipelines that an example creates with WebGPU, and what the browser says
// about them. The errors that Bevy gets only say that a module is invalid, but not why.
//
// It also finds out what the page waits for. WebKit's GPU process does everything in the order in which
// the page asks for it, and also compiles pipelines like that. So `getMappedRange`, which needs an
// answer, waits for all pipelines before it. After 15 seconds it gives up and returns nothing.
//
// These options in the page's address change what the browser has to do:
// - `paced` waits after each pipeline until the GPU process has compiled it, which shows how long that
//   took, and which one never ends.
// - `twice` creates each pipeline a second time, as the trial's second run did.

import { sendEvent } from './events.js';

const shaders = [];
/** The entry of each module in `shaders`. */
const shaderOf = new WeakMap();
/** How many pipelines the page asked for since the GPU process last gave an answer. */
let unansweredPipelines = 0;
/** What takes less isn't worth an event, in milliseconds. */
const longWait = 250;
/** Enough to see the first frames. */
const submitsToReport = 100;

/**
 * Starts recording, and returns the list that the shaders will be in. `noteError` takes the kind of an
 * error and its text, `options` are those in the page's address.
 */
export function recordWebGpu(noteError, options) {
  if ('GPUDevice' in window) {
    // Before the others, so that it measures the real function
    const waitForGpuProcess = options.has('paced') ? makeWait() : () => {};
    recordShaders(noteError);
    for (const kind of ['Render', 'Compute']) {
      recordPipelines(`create${kind}Pipeline`, options.has('twice'), waitForGpuProcess);
    }
    recordWaits(GPUBuffer.prototype, 'getMappedRange');
    recordWaits(GPUCanvasContext.prototype, 'getCurrentTexture');
    recordSubmits();
  }
  return shaders;
}

function recordShaders(noteError) {
  const createShaderModule = GPUDevice.prototype.createShaderModule;
  GPUDevice.prototype.createShaderModule = function (descriptor) {
    const module = createShaderModule.call(this, descriptor);
    const shader = { label: descriptor.label ?? '', code: descriptor.code, messages: [], pipelines: [] };
    shaders.push(shader);
    shaderOf.set(module, shader);
    module.getCompilationInfo().then(
      info => noteMessages(shader, info, noteError),
      error => noteError('shader', `No compilation info: ${error}`),
    );
    return module;
  };
}

function noteMessages(shader, { messages }, noteError) {
  shader.messages = messages.map(({ type, message, lineNum, linePos }) =>
    ({ type, message, lineNum, linePos }));
  for (const error of shader.messages.filter(({ type }) => type === 'error')) {
    noteError('shader', describe(shader, error));
  }
}

/** The message, and the lines of the shader around it. */
function describe(shader, { message, lineNum, linePos }) {
  const first = Math.max(lineNum - 4, 0);
  const around = shader.code.split('\n').slice(first, lineNum + 3)
    .map((line, index) => `${first + index + 1}: ${line}`);
  const name = `${shaders.indexOf(shader)} "${shader.label}" for ${shader.pipelines.join(', ') || 'no pipeline yet'}`;
  return `Shader ${name}, line ${lineNum}, column ${linePos}: ${message}\n${around.join('\n')}`;
}

function recordPipelines(name, isTwice, waitForGpuProcess) {
  const create = GPUDevice.prototype[name];
  const createAsync = GPUDevice.prototype[`${name}Async`];
  GPUDevice.prototype[name] = function (descriptor) {
    const label = `${name} "${descriptor.label ?? ''}"`;
    sendEvent(`${label} with shaders ${noteStages(descriptor).join(', ')}`);
    unansweredPipelines += 1;
    const pipeline = create.call(this, descriptor);
    if (isTwice) {
      // This one reports an error to its caller only, so Bevy sees each once
      createAsync.call(this, descriptor).catch(() => {});
    }
    waitForGpuProcess(this, label);
    return pipeline;
  };
}

/** Notes at each shader that this pipeline uses it, and returns their places in `shaders`. */
function noteStages(descriptor) {
  const used = [];
  for (const stage of ['vertex', 'fragment', 'compute']) {
    const shader = shaderOf.get(descriptor[stage]?.module);
    if (shader) {
      shader.pipelines.push(`${descriptor.label ?? ''} (${stage})`);
      used.push(shaders.indexOf(shader));
    }
  }
  return used;
}

/** Returns a function that waits until the GPU process has done all it was asked for, for a while. */
function makeWait() {
  const { createBuffer } = GPUDevice.prototype;
  const { getMappedRange, destroy } = GPUBuffer.prototype;
  // Each takes 15 seconds at most
  const attempts = 8;
  return (device, label) => {
    const start = performance.now();
    for (let attempt = 0; attempt < attempts; attempt++) {
      const buffer = createBuffer.call(device, {
        size: 4,
        usage: GPUBufferUsage.COPY_DST,
        mappedAtCreation: true,
      });
      const { byteLength } = getMappedRange.call(buffer);
      destroy.call(buffer);
      if (byteLength === 4) {
        unansweredPipelines = 0;
        sendEvent(`${label} took ${secondsSince(start)} s`);
        return;
      }
      sendEvent(`${label} isn't ready after ${secondsSince(start)} s`);
    }
  };
}

/** Reports each call that has to wait for pipelines, before and after, and each that took long. */
function recordWaits(prototype, name) {
  const original = prototype[name];
  prototype[name] = function (...values) {
    const call = `${name} for "${this.label ?? ''}"`;
    const pipelines = unansweredPipelines;
    if (pipelines > 0) {
      sendEvent(`${call} starts to wait for ${pipelines} pipelines`);
    }
    const start = performance.now();
    const result = original.apply(this, values);
    unansweredPipelines = 0;
    if (pipelines > 0 || performance.now() - start > longWait) {
      const size = result.byteLength === undefined ? '' : ` and got ${result.byteLength} bytes`;
      sendEvent(`${call} waited ${secondsSince(start)} s${size}`);
    }
    return result;
  };
}

/** Reports the first submits, and when the GPU has finished each. */
function recordSubmits() {
  const submit = GPUQueue.prototype.submit;
  let count = 0;
  GPUQueue.prototype.submit = function (commands) {
    count += 1;
    if (count > submitsToReport) {
      submit.call(this, commands);
      return;
    }
    const name = `submit ${count}`;
    const labels = Array.from(commands, ({ label }) => `"${label}"`);
    const start = performance.now();
    sendEvent(`${name} with ${labels.join(', ')}`);
    submit.call(this, commands);
    this.onSubmittedWorkDone().then(
      () => sendEvent(`${name} done after ${secondsSince(start)} s`),
      error => sendEvent(`${name} failed: ${error}`),
    );
  };
}

function secondsSince(start) {
  return ((performance.now() - start) / 1000).toFixed(2);
}
