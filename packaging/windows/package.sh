#!/usr/bin/env bash
# Builds the package for Windows on Ubuntu 24.04 and prints where it is.
#
# On Linux, every part that the GPU needs comes from Ubuntu itself. The Vulkan SDK for Windows
# would ask whoever builds to accept its terms. These packages are needed:
#   cmake ninja-build zip g++-mingw-w64-x86-64-posix glslc libvulkan-dev spirv-headers
# and Rust 1.97 with `rustup target add x86_64-pc-windows-gnu`. Newer ones may not work with this
# MinGW: what 1.101 builds crashes when it starts.
#
# Arguments go to `cargo build`.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
target=x86_64-pc-windows-gnu
work=$root/target/package
rm -rf target/package
mkdir -p "$work"

metadata=$(cargo metadata --locked --format-version 1)
of() { python3 -c "import json, sys; packages = json.load(sys.stdin)['packages']; print($1)" <<<"$metadata"; }
app=$(of "next(t['name'] for p in packages if p['name'] == 'recorder-app' for t in p['targets'] if t['kind'] == ['bin'])")
source=$(of "next(p['manifest_path'] for p in packages if p['name'] == 'transcribe-cpp-sys')")
source=$(dirname "$source")

# Speech is found by libraries that come ready made.
python3 -m pip download --quiet --no-deps --only-binary=:all: --platform win_amd64 \
    --require-hashes --requirement "$here/sherpa-onnx.txt" --dest "$work/wheel"
unzip -q "$work"/wheel/*.whl -d "$work/sherpa"

# The headers of Vulkan are the same everywhere, but those of Linux must not come along. The
# library to link against is only a list of names: the real one belongs to the driver.
vulkan=$work/vulkan
mkdir -p "$vulkan/include"
cp -r /usr/include/vulkan /usr/include/vk_video /usr/include/spirv "$vulkan/include/"
{
    printf 'LIBRARY vulkan-1.dll\nEXPORTS\n'
    nm --dynamic --defined-only /usr/lib/x86_64-linux-gnu/libvulkan.so.1 |
        awk '$3 ~ /^vk/ { sub(/@.*/, "", $3); print $3 }'
} >"$vulkan/vulkan-1.def"
x86_64-w64-mingw32-dlltool --input-def "$vulkan/vulkan-1.def" --output-lib "$vulkan/libvulkan-1.dll.a"

cmake -S "$source" -B "$work/build" -G Ninja -Wno-dev \
    -DCMAKE_TOOLCHAIN_FILE="$here/toolchain.cmake" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$work/transcribe" \
    -DTRANSCRIBE_INSTALL=ON \
    -DTRANSCRIBE_BUILD_SHARED=ON \
    -DTRANSCRIBE_BUILD_TESTS=OFF \
    -DTRANSCRIBE_BUILD_EXAMPLES=OFF \
    -DTRANSCRIBE_BUILD_TOOLS=OFF \
    -DTRANSCRIBE_GGML_BACKEND_DL=ON \
    -DTRANSCRIBE_USE_OPENMP=OFF \
    -DTRANSCRIBE_USE_SYSTEM_BLAS=OFF \
    -DTRANSCRIBE_X86_CONSERVATIVE=ON \
    -DGGML_CPU_ALL_VARIANTS=ON \
    -DTRANSCRIBE_VULKAN=ON \
    -DGGML_VULKAN_SPIRV_INCLUDE_DIR="$vulkan/include" \
    -DVulkan_INCLUDE_DIR="$vulkan/include" \
    -DVulkan_LIBRARY="$vulkan/libvulkan-1.dll.a" \
    -DVulkan_GLSLC_EXECUTABLE="$(command -v glslc)"
cmake --build "$work/build"
cmake --install "$work/build" >/dev/null

SHERPA_ONNX_LIB_DIR=$work/sherpa/sherpa_onnx/lib TRANSCRIBE_DIR=$work/transcribe \
    CARGO_TARGET_DIR=$work/cargo cargo build --release --locked --target "$target" \
    --package recorder-app --package recorder-transcriber "$@"

folder=$work/$app
built=$work/cargo/$target/release
mkdir -p "$folder/transcribe"
cp "$built/$app.exe" README.md LICENSE "$folder/"
cp "$built/transcribe.exe" "$work"/sherpa/sherpa_onnx/lib/{onnxruntime,sherpa-onnx-c-api}.dll "$folder/transcribe/"
cp "$work"/transcribe/bin/*.dll "$folder/transcribe/"
x86_64-w64-mingw32-strip "$folder"/transcribe/{ggml*,libtranscribe}.dll
# The crates are the same for both kinds of Windows target.
cargo xtask licenses x86_64-pc-windows-msvc "$folder/THIRD-PARTY.txt"

# A library that only this machine has would keep the app from starting anywhere else.
missing=$(
    find "$folder" -name '*.exe' -o -name '*.dll' |
        xargs -n 1 x86_64-w64-mingw32-objdump --private-headers |
        awk '/DLL Name:/ { print tolower($3) }' | sort -u |
        grep -vxF -f "$here/system-libraries.txt" |
        grep -vxF -f <(find "$folder" -name '*.dll' -printf '%f\n' | tr '[:upper:]' '[:lower:]') || true
)
if [ -n "$missing" ]; then
    echo "The package needs libraries that Windows does not have: $missing" >&2
    exit 1
fi

(cd "$work" && zip --quiet --recurse-paths "$app-windows-x64.zip" "$app")
# What is inside, to compare two packages without having both.
(cd "$folder" && find . -type f -printf '%s %P\n' | sort -k 2 | while read -r size file; do
    printf '%s %10d %s\n' "$(sha256sum "$file" | cut -c 1-64)" "$size" "$file"
done)
sha256sum "$work/$app-windows-x64.zip"
