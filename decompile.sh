#!/usr/bin/env bash
# Decompiles the functions at the given addresses with Ghidra.
root="$(cd "$(dirname "$0")/.." && pwd)"; w() { cygpath -w "$1"; }
export JAVA_HOME="$(w "$root/tools/jdk/jdk-25.0.5.1+2")" XDG_CONFIG_HOME="$(w "$root/tools/ghidra-home/config")" XDG_CACHE_HOME="$(w "$root/tools/ghidra-home/cache")"
args=""; for a in "$@"; do args="$args '$a'"; done
powershell.exe -NoProfile -Command "& '$(w "$root/tools/ghidra/ghidra_12.2_PUBLIC/support/analyzeHeadless.bat")' '$(w "$root/analysis/ghidra-project")' conquest -process Conquest.exe -noanalysis -readOnly -scriptPath '$(w "$root/recomp/ghidra")' -postScript DecompileAt.java $args" </dev/null 2>&1 | sed -n '/DecompileAt.java> /,/REPORT/p' | grep -v REPORT
