// Records the shaders and pipelines that an example creates with WebGPU, and what the browser says
// about them. The errors that Bevy gets only say that a module is invalid, but not why.

import { inlineTextureLets } from './inline-lets.js';

const shaders = [];
/** The entry of each module in `shaders`. */
const shaderOf = new WeakMap();

/**
 * Starts recording, and returns the list that the shaders will be in. `noteError` takes the kind of an
 * error and its text. With `inlineLets`, the browser gets each shader without textures in `let`.
 */
export function recordWebGpu(noteError, inlineLets) {
  if ('GPUDevice' in window) {
    recordShaders(noteError, inlineLets);
    recordPipelines('createRenderPipeline', noteError);
    recordPipelines('createComputePipeline', noteError);
  }
  return shaders;
}

function recordShaders(noteError, inlineLets) {
  const createShaderModule = GPUDevice.prototype.createShaderModule;
  GPUDevice.prototype.createShaderModule = function (original) {
    const code = inlineLets ? inlineTextureLets(original.code) : original.code;
    const module = createShaderModule.call(this, { ...original, code });
    const shader = { label: original.label ?? '', code, messages: [], pipelines: [] };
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

/**
 * Creates each pipeline a second time with the asynchronous function. That one reports an error to its
 * caller only, so Bevy sees the same errors as without the recorder.
 */
function recordPipelines(name, noteError) {
  const create = GPUDevice.prototype[name];
  const createAsync = GPUDevice.prototype[`${name}Async`];
  GPUDevice.prototype[name] = function (descriptor) {
    const label = descriptor.label ?? '';
    for (const stage of ['vertex', 'fragment', 'compute']) {
      shaderOf.get(descriptor[stage]?.module)?.pipelines.push(`${label} (${stage})`);
    }
    createAsync.call(this, descriptor).catch(error =>
      noteError('pipeline', `Pipeline "${label}": ${error.reason} ${error.message}`));
    return create.call(this, descriptor);
  };
}
