#!/usr/bin/env bash
# Build a self-contained Linux runtime tree for the HeadMorph packages.
# Usage: bundle_runtime.sh <headmorph-binary> <output-root>
set -euo pipefail

binary="$1"
root="$2"

if [ ! -x "$binary" ]; then
    echo "bundle_runtime.sh: executable not found: $binary" >&2
    exit 1
fi

rm -rf "$root"
mkdir -p \
    "$root/usr/bin" \
    "$root/usr/lib/headmorph" \
    "$root/usr/lib/headmorph-tools" \
    "$root/usr/share/headmorph/schemas" \
    "$root/usr/share/doc/headmorph/licenses"

cp -L "$binary" "$root/usr/lib/headmorph/headmorph"
chmod 0755 "$root/usr/lib/headmorph/headmorph"

cat > "$root/usr/bin/headmorph" <<'WRAPPER'
#!/bin/sh
set -eu
HERE=$(CDPATH= cd -- "$(dirname -- "$(readlink -f -- "$0")")" && pwd)
PREFIX=$(CDPATH= cd -- "$HERE/.." && pwd)
export LD_LIBRARY_PATH="$PREFIX/lib/headmorph${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export GSETTINGS_SCHEMA_DIR="$PREFIX/share/headmorph/schemas${GSETTINGS_SCHEMA_DIR:+:$GSETTINGS_SCHEMA_DIR}"
export XDG_DATA_DIRS="$PREFIX/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
export PATH="$PREFIX/lib/headmorph-tools:$PATH"
exec "$PREFIX/lib/headmorph/headmorph" "$@"
WRAPPER
chmod 0755 "$root/usr/bin/headmorph"

declare -A copied=()

copy_license_for() {
    local path="$1"
    local canonical package
    canonical=$(readlink -f "$path" 2>/dev/null || printf '%s' "$path")
    package=$(dpkg -S "$canonical" 2>/dev/null | head -n 1 | cut -d: -f1 || true)
    package=${package%%:*}
    if [ -n "$package" ] && [ -f "/usr/share/doc/$package/copyright" ] \
        && [ ! -f "$root/usr/share/doc/headmorph/licenses/$package.copyright" ]; then
        cp -L "/usr/share/doc/$package/copyright" \
            "$root/usr/share/doc/headmorph/licenses/$package.copyright"
    fi
}

collect_libraries() {
    local executable="$1"
    local line library name package
    while IFS= read -r line; do
        case "$line" in
            *"=>"*)
                library=$(printf '%s\n' "$line" | awk '{print $3}')
                ;;
            /*)
                library=$(printf '%s\n' "$line" | awk '{print $1}')
                ;;
            *)
                continue
                ;;
        esac
        [ -f "$library" ] || continue
        name=$(basename "$library")
        case "$name" in
            linux-vdso.so.*|ld-linux*.so.*|libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|libresolv.so.*|libutil.so.*|libgcc_s.so.*|libstdc++.so.*|libanl.so.*|libnss_*.so.*|libGL.so.*|libEGL.so.*|libGLX.so.*|libOpenGL.so.*|libGLdispatch.so.*|libglapi.so.*|libdrm.so.*|libgbm.so.*|libvulkan.so.*|libnvidia-*.so.*|libcuda.so.*)
                continue
                ;;
        esac
        if [ -z "${copied[$name]:-}" ]; then
            cp -L "$library" "$root/usr/lib/headmorph/$name"
            chmod 0644 "$root/usr/lib/headmorph/$name"
            copied["$name"]=1
            copy_license_for "$library"
        fi
    done < <(ldd "$executable" 2>/dev/null)
}

collect_libraries "$binary"

# curl is used to download catalog measurement CSVs on demand.
if curl_path=$(command -v curl); then
    cp -L "$curl_path" "$root/usr/lib/headmorph-tools/curl"
    chmod 0755 "$root/usr/lib/headmorph-tools/curl"
    copy_license_for "$curl_path"
    collect_libraries "$curl_path"
fi

if [ -d /usr/share/glib-2.0/schemas ]; then
    cp -aL /usr/share/glib-2.0/schemas/. "$root/usr/share/headmorph/schemas/"
    if [ -f /usr/share/glib-2.0/schemas/gschemas.compiled ]; then
        copy_license_for /usr/share/glib-2.0/schemas/gschemas.compiled
    fi
fi

for library in "$root/usr/lib/headmorph/"*.so*; do
    [ -f "$library" ] || continue
    patchelf --set-rpath '$ORIGIN' "$library"
done
patchelf --set-rpath '$ORIGIN/../lib/headmorph' "$root/usr/lib/headmorph/headmorph"

echo "bundled $(find "$root/usr/lib/headmorph" -maxdepth 1 -type f | wc -l) libraries into $root"
