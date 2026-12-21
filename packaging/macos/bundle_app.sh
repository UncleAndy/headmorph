#!/usr/bin/env bash
# Build a self-contained HeadMorph.app bundle from the release binary.
# Usage: bundle_app.sh <output.app> <version> <headmorph-binary>
set -euo pipefail

app="$1"
version="$2"
binary="$3"
brew_prefix="${HOMEBREW_PREFIX:-$(brew --prefix)}"

if [ ! -x "$binary" ]; then
    echo "bundle_app.sh: executable not found: $binary" >&2
    exit 1
fi
if ! command -v dylibbundler >/dev/null 2>&1; then
    echo "bundle_app.sh: dylibbundler is required (brew install dylibbundler)" >&2
    exit 1
fi

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"

install -m 755 "$binary" "$app/Contents/MacOS/headmorph-bin"
sed "s/@VERSION@/${version}/g" packaging/macos/Info.plist.in > "$app/Contents/Info.plist"

dylibbundler -od -b \
    -x "$app/Contents/MacOS/headmorph-bin" \
    -d "$app/Contents/Frameworks" \
    -p "@executable_path/../Frameworks/"

resources="$app/Contents/Resources"
mkdir -p "$resources/share" "$resources/lib"
for directory in glib-2.0 icons themes; do
    if [ -d "$brew_prefix/share/$directory" ]; then
        cp -R "$brew_prefix/share/$directory" "$resources/share/"
    fi
done
if [ -d "$brew_prefix/etc/gtk-4.0" ]; then
    mkdir -p "$resources/etc"
    cp -R "$brew_prefix/etc/gtk-4.0" "$resources/etc/"
fi
if [ -d "$brew_prefix/lib/gdk-pixbuf-2.0" ]; then
    cp -R "$brew_prefix/lib/gdk-pixbuf-2.0" "$resources/lib/"
fi
if [ -d "$resources/share/glib-2.0/schemas" ]; then
    glib-compile-schemas "$resources/share/glib-2.0/schemas"
fi

licenses="$resources/licenses"
mkdir -p "$licenses"
if [ -d "$brew_prefix/Cellar" ]; then
    while IFS= read -r -d '' license_file; do
        flat="${license_file#"$brew_prefix/Cellar/"}"
        flat="${flat//\//__}"
        cp -L "$license_file" "$licenses/$flat"
    done < <(find "$brew_prefix/Cellar" -maxdepth 3 -type f \
        \( -iname 'COPYING*' -o -iname 'LICENSE*' -o -iname 'COPYRIGHT*' -o -iname 'LICENCE*' \) \
        -print0)
fi

cat > "$app/Contents/MacOS/headmorph" <<'LAUNCHER'
#!/bin/sh
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
RESOURCES="$HERE/../Resources"
export GTK_DATA_PREFIX="$RESOURCES"
export XDG_DATA_DIRS="$RESOURCES/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
export GSETTINGS_SCHEMA_DIR="$RESOURCES/share/glib-2.0/schemas"
if [ -f "$RESOURCES/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache" ]; then
    export GDK_PIXBUF_MODULE_FILE="$RESOURCES/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"
fi
exec "$HERE/headmorph-bin" "$@"
LAUNCHER
chmod 755 "$app/Contents/MacOS/headmorph"

echo "bundled $(find "$app/Contents/Frameworks" -maxdepth 1 -type f | wc -l | tr -d ' ') dylibs into $app"
