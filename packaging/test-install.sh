#!/bin/sh
# Installs the package from dist/ on a clean system, starts the app on a display that nobody sees,
# checks the browser's sandbox, and removes it again. Run as root, in a container or a throwaway
# machine. The app can't reach any site: its proxy doesn't exist.
# KEEP_USER: an existing user to run the app as. Otherwise one is made.
set -eu
cd "$(dirname "$0")/.."

echo "== install"
if command -v apt-get >/dev/null; then
    export DEBIAN_FRONTEND=noninteractive
    repository=/etc/apt/sources.list.d/kosmicapps.sources
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends ./dist/kosmic-workspace_*.deb >/dev/null
    grep -q packages.kosmicapps.com "$repository"
    missing=$(LD_LIBRARY_PATH=/usr/lib/kosmic-workspace ldd /usr/lib/kosmic-workspace/kosmic-workspace /usr/lib/kosmic-workspace/libcef.so | grep 'not found' || true)
    rm "$repository" # Not live yet when this runs; what's below doesn't need it.
    apt-get install -y -qq --no-install-recommends weston mesa-vulkan-drivers dbus-daemon procps fonts-dejavu-core >/dev/null 2>&1 \
        || apt-get install -y -qq --no-install-recommends weston mesa-vulkan-drivers dbus procps fonts-dejavu-core >/dev/null
else
    repository=/etc/yum.repos.d/kosmicapps.repo
    dnf install -y -q --setopt=install_weak_deps=False ./dist/kosmic-workspace-*.rpm >/dev/null
    grep -q packages.kosmicapps.com "$repository"
    missing=$(LD_LIBRARY_PATH=/usr/lib/kosmic-workspace ldd /usr/lib/kosmic-workspace/kosmic-workspace /usr/lib/kosmic-workspace/libcef.so | grep 'not found' || true)
    rm "$repository"
    dnf install -y -q --setopt=install_weak_deps=False weston mesa-vulkan-drivers dbus-daemon procps-ng util-linux dejavu-sans-fonts >/dev/null
fi
if [ -n "$missing" ]; then
    echo "Missing libraries: $missing" >&2
    exit 1
fi

echo "== start"
user=${KEEP_USER:-tester}
id "$user" >/dev/null 2>&1 || useradd -m "$user"
run=$(mktemp -d)
cat > "$run/start.sh" <<'INNER'
export XDG_RUNTIME_DIR="$1/runtime" HOME="$1/home" XDG_SESSION_TYPE=wayland LIBGL_ALWAYS_SOFTWARE=1
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME DISPLAY
mkdir -p "$HOME"; mkdir -m 700 "$XDG_RUNTIME_DIR"
weston --backend=headless --socket=wayland-test --idle-time=0 > "$1/weston.log" 2>&1 &
weston=$!
sleep 2
export WAYLAND_DISPLAY=wayland-test
export KOSMIC_WORKSPACE_CEF_FLAGS="proxy-server=http://127.0.0.1:9 password-store=basic"
timeout 25 dbus-run-session -- kosmic-workspace > "$1/app.log" 2>&1
echo "$?" > "$1/exit"
kill "$weston"
INNER
chown -R "$user" "$run"
su "$user" -s /bin/sh -c "sh '$run/start.sh' '$run'" &
sleep 17
# Sandboxed helpers have a process space of their own (more numbers in NSpid than the app has) and
# a system call filter (Seccomp 2). Pages are forked from "zygote" helpers and keep that name.
spaces() { awk '/^NSpid:/ { print NF - 1 }' "/proc/$1/status" 2>/dev/null || echo 0; }
main=$(pgrep -o -f '^/usr/lib/kosmic-workspace/kosmic-workspace' || true)
sandboxed=0
for pid in $(pgrep -f 'kosmic-workspace --type=zygote' || true); do
    if [ "$(spaces "$pid")" -gt "$(spaces "$main")" ] && grep -q '^Seccomp:[[:space:]]*2' "/proc/$pid/status"; then
        sandboxed=$((sandboxed + 1))
    fi
done
wait
echo "Exit $(cat "$run/exit") (124 means it was still running), sandboxed pages: $sandboxed"
if [ "$(cat "$run/exit")" != 124 ] || [ "$sandboxed" = 0 ]; then
    tail -n 40 "$run/app.log" "$run/weston.log" >&2
    exit 1
fi

echo "== remove"
if command -v apt-get >/dev/null; then
    apt-get purge -y -qq kosmic-workspace >/dev/null
else
    dnf remove -y -q kosmic-workspace >/dev/null
fi
test ! -e /usr/bin/kosmic-workspace
test ! -e /usr/lib/kosmic-workspace
test ! -e "$repository"
echo "== passed"
