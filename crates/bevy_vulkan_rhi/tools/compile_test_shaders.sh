#!/usr/bin/env bash
# Compiles the RHI's GLSL device-test shaders in src/test_shaders to the
# SPIR-V files checked in beside them, using glslc for Vulkan 1.3.
#
# Usage: compile_test_shaders.sh [--check]
#   --check  compile into a scratch directory and fail if any checked-in
#            .spv differs, without touching the checked-in files.
#
# Touches only src/test_shaders/*.spv (and, with --check, a scratch
# directory it removes on exit). Needs glslc on PATH.
set -euo pipefail

shader_dir="$(cd "$(dirname "$0")/../src/test_shaders" && pwd)"
check=false
if [[ "${1:-}" == "--check" ]]; then
    check=true
fi

if ! command -v glslc >/dev/null; then
    echo "glslc is needed; install shaderc" >&2
    exit 1
fi

output_dir="${shader_dir}"
if "${check}"; then
    output_dir="$(mktemp -d)"
    trap 'rm -rf "${output_dir}"' EXIT
fi

status=0
for source in "${shader_dir}"/*.comp "${shader_dir}"/*.vert "${shader_dir}"/*.tesc \
    "${shader_dir}"/*.tese "${shader_dir}"/*.frag "${shader_dir}"/*.rgen \
    "${shader_dir}"/*.rmiss "${shader_dir}"/*.rchit "${shader_dir}"/*.task \
    "${shader_dir}"/*.mesh; do
    # Skip a pattern that matched no files.
    [[ -e "${source}" ]] || continue
    name="$(basename "${source}")"
    glslc --target-env=vulkan1.3 -O -o "${output_dir}/${name}.spv" "${source}"
    if "${check}" && ! cmp -s "${output_dir}/${name}.spv" "${shader_dir}/${name}.spv"; then
        echo "stale: ${name}.spv" >&2
        status=1
    fi
done
exit "${status}"
