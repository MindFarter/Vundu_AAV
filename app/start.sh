#!/bin/sh
# Picks the quicker build when this processor can run it.
here=/usr/local/bin/vundu-aav
if [ -x $here-v3 ] && grep -qm1 '^flags.* avx2 .*' /proc/cpuinfo && grep -qm1 '^flags.* bmi2 .*' /proc/cpuinfo && grep -qm1 '^flags.* fma .*' /proc/cpuinfo; then exec $here-v3 "$@"; fi
exec $here-any "$@"
