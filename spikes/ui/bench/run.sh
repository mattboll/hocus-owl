#!/bin/sh
# run.sh DISPLAY_NUM OUTFILE PROGRAM [ARGS]: one program in a fresh Xvfb,
# fresh HOME/XDG dirs, no session bus, no GPU (an empty /dev/dri in its own
# mount namespace), CPU 0-3. Extra variables come in through SPIKE_ENV.
set -u
d=$1; out=$2; shift 2
base=$(mktemp -d "${TMPDIR:-/tmp}/owl-XXXX")
mkdir -p $base/home $base/run $base/cfg $base/cache; chmod 700 $base/run
Xvfb :$d -screen 0 1600x1000x24 -nolisten tcp >/dev/null 2>&1 &
xp=$!
sleep 1
env -i HOME=$base/home XDG_RUNTIME_DIR=$base/run XDG_CONFIG_HOME=$base/cfg XDG_CACHE_HOME=$base/cache \
  PATH=/usr/bin:/bin DISPLAY=:$d LANG=C.UTF-8 VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  WGPU_BACKEND=vulkan ${SPIKE_ENV:-} \
  taskset -c 0-3 unshare -r -m sh -c 'mount -t tmpfs none /dev/dri && exec "$@"' sh "$@" > $out 2>&1
rc=$?
kill $xp; wait $xp 2>/dev/null
exit $rc
