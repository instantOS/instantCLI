#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"
prepare_ins_binary
setup_test_env
trap cleanup_test_env EXIT

mkdir -p "${TEST_ROOT}/bin" "${HOME}/.config/instantos/default"
export TERMINAL_RECORD="${TEST_ROOT}/terminal-argv"
unset TERMINAL
cat >"${TEST_ROOT}/bin/foot" <<'TERMINAL_SCRIPT'
#!/bin/sh
printf '%s\n' "$@" > "$TERMINAL_RECORD"
exit "${TERMINAL_STATUS:-0}"
TERMINAL_SCRIPT
chmod +x "${TEST_ROOT}/bin/foot"
cp "${TEST_ROOT}/bin/foot" "${TEST_ROOT}/bin/alacritty"
alias_path="${HOME}/.config/instantos/default/terminal"
ln -s "${TEST_ROOT}/bin/foot" "${alias_path}"

# Exercise both early dispatch and normal CLI dispatch with a global option.
for prefix in early normal; do
	args=(terminal --app-id org.instantos.scratchpad.notes --title 'Notes with spaces' -- printf 'hello world')
	if [[ "${prefix}" = normal ]]; then args=(--no-color "${args[@]}"); fi
	env PATH="${TEST_ROOT}/bin" WAYLAND_DISPLAY=test "${INS_BIN}" "${args[@]}"
	expected=$'--app-id\norg.instantos.scratchpad.notes\n--title\nNotes with spaces\n--\nprintf\nhello world'
	[[ "$(cat "${TERMINAL_RECORD}")" = "${expected}" ]]
done

# A settings change takes effect on the next invocation, including its dialect.
ln -sf "${TEST_ROOT}/bin/alacritty" "${alias_path}"
"${INS_BIN}" terminal --app-id notes -- printf 'hello world'
[[ "$(cat "${TERMINAL_RECORD}")" = $'--class\nnotes\n-e\nprintf\nhello world' ]]

# A dangling preference falls back, without modifying the saved preference.
ln -sf "${TEST_ROOT}/absent" "${alias_path}"
env PATH="${TEST_ROOT}/bin" WAYLAND_DISPLAY=test "${INS_BIN}" terminal -- printf fallback
[[ "$(cat "${TERMINAL_RECORD}")" = $'--\nprintf\nfallback' ]]
[[ "$(readlink "${alias_path}")" = "${TEST_ROOT}/absent" ]]

# Explicit setup owns persistent repair.
env PATH="${TEST_ROOT}/bin" WAYLAND_DISPLAY=test "${INS_BIN}" terminal --ensure-default
[[ "$(readlink "${alias_path}")" = "${TEST_ROOT}/bin/foot" ]]

status=0
env PATH="${TEST_ROOT}/bin" WAYLAND_DISPLAY=test TERMINAL_STATUS=127 "${INS_BIN}" terminal || status=$?
[[ "${status}" = 127 ]]
status=0
"${INS_BIN}" terminal --terminal "${TEST_ROOT}/absent" 2>/dev/null || status=$?
[[ "${status}" = 127 ]]

# A Steam-launched game menu replaces the wrapper with the terminal, so Steam
# keeps the shortcut session alive until the terminal exits. Older shortcuts
# omit --from-steam, so SteamGameId in the inherited environment must also
# keep the session attached. The nested command must use APPIMAGE, not the
# temporary current_exe mount.
export STEAM_TERMINAL_RECORD="${TEST_ROOT}/steam-terminal"
cat >"${TEST_ROOT}/bin/fake-terminal" <<'TERMINAL_SCRIPT'
#!/bin/sh
{
	printf '%s\n' "$$"
	printf '%s\n' "$@"
} > "${STEAM_TERMINAL_RECORD}"
TERMINAL_SCRIPT
chmod +x "${TEST_ROOT}/bin/fake-terminal"
env TERMINAL="${TEST_ROOT}/bin/fake-terminal" \
	APPIMAGE="${TEST_ROOT}/ins.AppImage" \
	SteamGameId=123 \
	"${INS_BIN}" game menu --gui &
steam_pid=$!
wait "${steam_pid}"
steam_args="$(tail -n +2 "${STEAM_TERMINAL_RECORD}")"
[[ "$(head -n 1 "${STEAM_TERMINAL_RECORD}")" = "${steam_pid}" ]]
grep -Fxq -- "${TEST_ROOT}/ins.AppImage" <<<"${steam_args}"
[[ "$(tail -n 3 <<<"${steam_args}")" = $'game\nmenu\n--from-steam' ]]
if grep -q '^ID=steamos' /etc/os-release 2>/dev/null; then
	grep -Fxq -- "--appimage-extract-and-run" <<<"${steam_args}"
fi
printf 'Terminal launch integration checks passed\n'
