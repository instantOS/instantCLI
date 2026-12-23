#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"
prepare_ins_binary
setup_test_env
export STEAM_TERMINAL_RECORD="${TEST_ROOT}/steam-terminal"
export STEAM_ORPHAN_RECORD="${TEST_ROOT}/steam-orphan"
export STEAM_RELEASE_FILE="${TEST_ROOT}/steam-release"
cleanup_terminal_test() {
	if [[ -f "${STEAM_ORPHAN_RECORD}" ]]; then
		local orphan_pid
		orphan_pid="$(cat "${STEAM_ORPHAN_RECORD}")"
		if [[ -n "${orphan_pid}" ]]; then
			kill "${orphan_pid}" 2>/dev/null || true
		fi
	fi
	cleanup_test_env
}
trap cleanup_terminal_test EXIT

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

# A Steam-launched game menu keeps the launcher process alive until the
# terminal exits and cleans up helpers detached from the terminal. Older
# shortcuts omit --from-steam, so SteamGameId in the inherited environment
# must also keep the session attached. The nested command must use APPIMAGE,
# not the temporary current_exe mount.
cat >"${TEST_ROOT}/bin/fake-terminal" <<'TERMINAL_SCRIPT'
#!/bin/sh
{
	printf '%s\n' "$$"
	printf '%s\n' "$@"
} > "${STEAM_TERMINAL_RECORD}"
/bin/sleep 30 </dev/null >/dev/null 2>&1 &
echo "$!" > "${STEAM_ORPHAN_RECORD}"
while [ ! -e "${STEAM_RELEASE_FILE}" ]; do
	/bin/sleep 0.05
done
TERMINAL_SCRIPT
chmod +x "${TEST_ROOT}/bin/fake-terminal"
env TERMINAL="${TEST_ROOT}/bin/fake-terminal" \
	APPIMAGE="${TEST_ROOT}/ins.AppImage" \
	SteamGameId=123 \
	"${INS_BIN}" game menu --gui &
steam_pid=$!
for _ in $(seq 1 200); do
	if [[ -s "${STEAM_TERMINAL_RECORD}" && -s "${STEAM_ORPHAN_RECORD}" ]]; then
		break
	fi
	/bin/sleep 0.02
done
[[ -s "${STEAM_TERMINAL_RECORD}" ]]
[[ -s "${STEAM_ORPHAN_RECORD}" ]]
kill -0 "${steam_pid}"
touch "${STEAM_RELEASE_FILE}"
wait "${steam_pid}"
steam_args="$(tail -n +2 "${STEAM_TERMINAL_RECORD}")"
grep -Fxq -- "${TEST_ROOT}/ins.AppImage" <<<"${steam_args}"
[[ "$(tail -n 3 <<<"${steam_args}")" = $'game\nmenu\n--from-steam' ]]
if grep -q '^ID=steamos' /etc/os-release 2>/dev/null; then
	grep -Fxq -- "--appimage-extract-and-run" <<<"${steam_args}"
fi
orphan_pid="$(cat "${STEAM_ORPHAN_RECORD}")"
for _ in $(seq 1 100); do
	if [[ ! -e "/proc/${orphan_pid}" ]]; then
		break
	fi
	/bin/sleep 0.02
done
[[ ! -e "/proc/${orphan_pid}" ]]
printf 'Terminal launch integration checks passed\n'
