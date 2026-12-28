#!/usr/bin/env bash
# backup.sh [folder] : one ZIP file with everything that cannot be got again:
# the source with its whole history, what Ghidra found out about the game, the
# notes, and the finished programs. It then unpacks the ZIP again and proves
# that the source can be restored from it.
#
# NOT inside: the game itself, saved games and settings, the build tools.
# Inside is translated code of the game: the file is for you alone.
# Put it on a USB stick or another PC. This script uploads nothing.
set -euo pipefail
cd "$(dirname "$0")"
top="$(cd .. && pwd)"
to="$(cd "${1:-$top}" && pwd)"
[ -z "$(git status --porcelain)" ] || { echo "STOP: there are changes that are not committed:"; git status --short; exit 1; }
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
name="Conquest Rust source $version, $(date +%Y-%m-%d)"
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
in="$work/in/$name"; mkdir -p "$in"

git bundle create -q "$in/source.bundle" --all
# Ghidra's project (150 MB) can be made again; its export and the notes cannot be so easily.
( cd "$top" && tar cf - --exclude='ghidra-project' --exclude='ghidra-home' analysis ) | tar xf - -C "$in"
# The programs that friends got, and those built last if they are not given out yet. Only files:
# a folder "user" that somebody's first start left there holds a private key.
shown() { [ ! -f "$1" ] || FILE="$(cygpath -wa "$1")" powershell.exe -NoProfile -Command '(Get-Item -LiteralPath $env:FILE).VersionInfo.FileVersion' | tr -d '\r'; }
files() { find "$1" -maxdepth 1 -type f -name "$2" -print0 2>/dev/null || true; }
given=""; old=""; if [ -n "$(files "$top/For your friend" '*' | tr '\0' '\n')" ]; then
    mkdir "$in/programs"; files "$top/For your friend" '*' | xargs -0 cp -p -t "$in/programs"; given="$(shown "$in/programs/Conquest Launcher.exe")"
    old="
programs        the finished programs of version ${given:-?}, as they were given to friends"; fi
new=""; built="$(shown "launcher/dist/Conquest Launcher.exe")"; if [ -n "$built" ] && [ "$given" != "$built" ] && [ -f "dist/Conquest Rust.exe" ]; then
    mkdir "$in/programs $built"; cp -p "dist/Conquest Rust.exe" launcher/dist/* "$in/programs $built/"
    new="
programs $built  the programs built last, not given out yet"; fi
# The lists for the owner that lie beside the source; README and BUILD.md speak of them.
lists=""; if [ -n "$(files "$top" '*.md' | tr '\0' '\n')" ]; then
    mkdir "$in/lists"; files "$top" '*.md' | xargs -0 cp -p -t "$in/lists"
    lists="
lists           the lists that lay beside the source, such as \"Going public\""; fi
cp docs/BUILD.md "$in/BUILD.md"
cat > "$in/READ ME FIRST.txt" <<TEXT
Backup of the project "Conquest Rust", version $version, $(date +'%d %B %Y').

source.bundle   the whole source with its history (a git bundle)
analysis        what Ghidra found out about the game, and all notes$old$new$lists
BUILD.md        how to build the programs on a new PC
SHA256.txt      the sums of all files here: sha256sum -c SHA256.txt

GET THE SOURCE BACK
1. Install Git for Windows.
2. Make a new folder and put "analysis" and your copy of the game into it, the
   game in a folder called "The Lord of the Rings Conquest".
3. Open Git Bash in that folder and type:
      git clone -b master "path to this folder/source.bundle" recomp
4. Go on with BUILD.md.

For you alone: the programs and the analysis contain translated code and data
of the game. Saved games and settings are not in here (folder Play\\user).
TEXT
sed -i 's/$/\r/' "$in/READ ME FIRST.txt"
( cd "$in" && find . -type f ! -name SHA256.txt -print0 | sort -z | xargs -0 sha256sum > SHA256.txt )

# With / in its names, so that other systems unpack it too.
powershell.exe -NoProfile -Command "\$ErrorActionPreference='Stop'; [AppContext]::SetSwitch('Switch.System.IO.Compression.ZipFile.UseBackslash', \$false); Add-Type -A System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::CreateFromDirectory('$(cygpath -w "$work/in")', '$(cygpath -w "$work")\\new.zip'); [IO.Compression.ZipFile]::ExtractToDirectory('$(cygpath -w "$work")\\new.zip', '$(cygpath -w "$work")\\out')"
( cd "$work/out/$name" && sha256sum --quiet -c SHA256.txt && echo "unpacked again: every file is the same" )
git clone -q -b "$(git branch --show-current)" "$work/out/$name/source.bundle" "$work/again"
if ! { [ "$(git -C "$work/again" rev-parse HEAD)" = "$(git rev-parse HEAD)" ] && [ -z "$(git -C "$work/again" status --porcelain)" ] &&
    cmp -s <(git ls-files -s) <(git -C "$work/again" ls-files -s); }; then echo "STOP: what comes back from the ZIP is not the same source"; exit 1; fi
echo "restored from the ZIP: the same source, $(git -C "$work/again" rev-list --count HEAD) steps of history"
if [ -e "$to/$name.zip" ]; then mkdir -p backup; mv "$to/$name.zip" "backup/$name, before $(date +%H%M%S).zip"; fi
mv "$work/new.zip" "$to/$name.zip"
echo "$(( $(stat -c %s "$to/$name.zip") / 1048576 )) MB: $to/$name.zip"
