// Replaces the names that a shader gives to textures and samplers with `let` by the textures and
// samplers themselves. Safari 27 lacks the language extension `texture_and_sampler_let`, and rejects
// such a shader. This shows whether anything else is wrong with it.
//
// It isn't a WGSL parser, but relies on how Bevy's shaders arrive: with one statement on each line.

export function inlineTextureLets(code) {
  const globals = new Set(
    Array.from(code.matchAll(/\bvar\s+(\w+)\s*:\s*(?:texture_|sampler)/g), ([, name]) => name),
  );
  /** For each open block, what the names in it stand for. */
  const blocks = [new Map()];
  return code.split('\n').map(line => {
    if (line.trimStart().startsWith('}')) {
      blocks.pop();
    }
    const [, name, value] = line.match(/^\s*let (\w+) = (\w+);\s*$/) ?? [];
    const isTexture = globals.has(value);
    if (isTexture) {
      blocks.at(-1).set(name, value);
    }
    // The line stays, so that the numbers of the lines do
    const result = isTexture ? '' : replaceNames(line, blocks);
    updateBlocks(blocks, line);
    return result;
  }).join('\n');
}

function replaceNames(line, blocks) {
  // A name after a dot is a field
  return line.replace(/(?<![.\w])[A-Za-z_]\w*/g, name =>
    blocks.findLast(names => names.has(name))?.get(name) ?? name);
}

/** Opens and closes blocks. The caller has closed the one that ends where the line starts. */
function updateBlocks(blocks, line) {
  const braces = line.trimStart().replace(/^}/, '').match(/[{}]/g) ?? [];
  for (const brace of braces) {
    if (brace === '{') {
      blocks.push(new Map());
    } else {
      blocks.pop();
    }
  }
}
