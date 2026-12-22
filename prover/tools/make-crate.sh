#!/usr/bin/env bash
# Makes crate/{ins,core_perc,rc}/src, which the prover reads, from annotated/, which rattlec builds to the mainnet bytes.
# The edits are mechanical. The full diff goes to out/crate.diff (published copy: logs/crate.diff):
#   1. #[path = ".."] mod x;          the path is dropped, the modules sit side by side (Rattle has no #[path] to .rt)
#   2. #[entrypoint]                  the rattlec attribute is dropped, `entrypoint` becomes pub (crate/whole calls it)
#   3. b"..".as_ptr(), "..".as_ptr()  a u64 in rattlec and a *const u8 in Rattle: wrapped in sol::address_of*
#   4. pub on struct fields           rattlec does not check field privacy across modules, Rattle does
#   5. only rc: numbers read from accounts inside an expression get names (tools/name_reads.py)
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
src=$here/annotated
lib=$src/vendor/rattlec-109dccc/lib
log=$here/out/crate.diff
mkdir -p "$here/out"
: > "$log"

convert() { # FROM TO [TEXT_TO_EDIT, if it is not FROM]
  mkdir -p "$(dirname "$2")"
  sed -E \
    -e '/^#\[path = ".*"\]$/s/.*/\/\/ path/' \
    -e 's/^#\[entrypoint\]$/\/\/ entrypoint/' \
    -e 's/^fn entrypoint\(/pub fn entrypoint(/' \
    -e 's/(^|[^A-Za-z0-9_])b("([^"\\]|\\.)*")\.as_ptr\(\)/\1sol::address_of(b\2)/g' \
    -e 's/("([^"\\]|\\.)*")\.as_ptr\(\)/sol::address_of_str(\1)/g' \
    -e '/^(#\[repr\(C\)\]|pub struct )/,/^\}/s/^    ([a-z_0-9]+: )/    pub \1/' \
    "${3:-$1}" > "$2"
  local from=${1#"$here"/} to=${2#"$here"/}
  (cd "$here" && diff -u --label "$from" --label "$to" "$from" "$to") >> "$log" || true
}

ins=$here/crate/ins/src
convert "$src/programs/ins/ins.rt" "$ins/lib.rt"
convert "$src/programs/common/layout.rt" "$ins/layout.rt"
convert "$src/programs/common/accounts.rt" "$ins/accounts.rt"
convert "$lib/cpi.rt" "$ins/cpi.rt"
convert "$lib/system.rt" "$ins/system.rt"

core=$here/crate/core_perc/src
convert "$src/programs/core/core.rt" "$core/lib.rt"
convert "$src/programs/core/kern.rt" "$core/kern.rt"
convert "$src/programs/common/accounts.rt" "$core/accounts.rt"
convert "$lib/cpi.rt" "$core/cpi.rt"
convert "$lib/system.rt" "$core/system.rt"
convert "$lib/token.rt" "$core/token.rt"

rc=$here/crate/rc/src
named=$(mktemp)
trap 'rm -f "$named"' EXIT
python3 "$here/tools/name_reads.py" "$src/programs/rc/rc.rt" "$named"
convert "$src/programs/rc/rc.rt" "$rc/lib.rt" "$named"
convert "$src/programs/common/accounts.rt" "$rc/accounts.rt"
convert "$lib/cpi.rt" "$rc/cpi.rt"

echo "crate/ is ready, lines edited: $(grep -c '^+[^+]' "$log"), diff in out/crate.diff"
