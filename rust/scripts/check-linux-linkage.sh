#!/usr/bin/env bash
# Run inside the Linux builder before packaging each release.
set -euo pipefail
export LC_ALL=C
node=$1
reconciler=$2

needed=$(readelf -Wd "$node" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
if ! grep -Fxq libc.so.6 <<<"$needed"; then
  echo "$node must use the host glibc" >&2
  exit 1
fi
for lib in $needed; do
  case $lib in
    libc.so.6|libm.so.6|libgcc_s.so.1|ld-linux-x86-64.so.2|ld-linux-aarch64.so.1) ;;
    *) echo "Unexpected dependency $lib in $node" >&2; exit 1 ;;
  esac
done

# A newer builder can raise the host requirement without changing the sonames.
glibc=$(readelf -WV "$node" | sed -n 's/.*Name: GLIBC_\([0-9.]*\) .*/\1/p' | sort -V | tail -1)
if [[ -z $glibc ]] || ! printf '%s\n' "$glibc" 2.34 | sort -VC; then
  echo "$node requires glibc $glibc, expected at most 2.34" >&2
  exit 1
fi

headers=$(readelf -Wdl "$reconciler")
if grep -E 'NEEDED|INTERP' <<<"$headers"; then
  echo "$reconciler must be statically linked" >&2
  exit 1
fi
