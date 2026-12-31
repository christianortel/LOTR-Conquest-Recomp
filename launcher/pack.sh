#!/usr/bin/env bash
# pack.sh <folder with the two tested programs> : the ZIP for players, its sum, and the notes with that sum.
# "Release <version>" beside the source must already hold "Release notes.md" (with @SUM@) and newest.txt.
# It signs newest.txt for the button "Update" (sign.mjs), and publishes nothing.
set -e
here="$(cd "$(dirname "$0")" && pwd)"; top="$(cd "$here/../.." && pwd)"; from="$(cd "$1" && pwd)"
v="$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -1)"
out="$top/Release $v"; name="The Lord of the Rings Conquest Recompilation $v"; zip="The-Lord-of-the-Rings-Conquest-Recompilation-$v-windows.zip"
[ -f "$out/Release notes.md" ] && [ -f "$out/newest.txt" ] || { echo "no notes or newest.txt in $out"; exit 1; }
grep -q "^version $v" "$out/newest.txt" && grep -q "Version $v" "$here/for-players/READ ME FIRST.txt"
w="$(mktemp -d)"; mkdir "$w/$name"
cp "$from/Conquest Launcher.exe" "$from/Conquest Rust.exe" "$here/for-players/"*.txt "$here/for-players/recomplauncher.json" "$w/$name/"
sed -i "s/\r*$/\r/" "$w/$name/"*.txt # line ends of Windows
if grep -aq CONQUEST_TRY_UPDATE "$w/$name/"*.exe; then echo "STOP: a build for tests/update.sh"; exit 1; fi
rm -f "$out/$zip"
# tar.exe of Windows: it writes a ZIP when the name ends in .zip
( cd "$w" && "$(cygpath "$SYSTEMROOT")/System32/tar.exe" -a -cf "$zip" "$name" ) && mv "$w/$zip" "$out/"
( cd "$out" && sha256sum "$zip" | sed 's/ \*/  /' > SHA256SUMS.txt )
s="$(cut -c1-64 "$out/SHA256SUMS.txt")"
sed -i -E "s/@SUM@|\`[0-9a-f]{64}\`/\`$s\`/; s/\`\`/\`/g" "$out/Release notes.md"
# The button "Update" of the launchers out there takes only what is signed.
( cd "$here" && node sign.mjs sign "$(cygpath -m "$out")" && node sign.mjs check "$(cygpath -m "$out")" )
rm -r "$w"; unzip -l "$out/$zip"; cat "$out/SHA256SUMS.txt"; grep -n "SHA-256" "$out/Release notes.md"
