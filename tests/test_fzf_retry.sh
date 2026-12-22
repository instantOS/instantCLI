#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

setup_test_env
trap cleanup_test_env EXIT

# Simulate an AppImage or system PATH whose fzf is too old. mise can provide a
# newer fzf, but the retried process must use that binary instead of looping on
# the old one.
mkdir -p "${TEST_ROOT}/oldbin" "${TEST_ROOT}/newbin"
cat >"${TEST_ROOT}/oldbin/fzf" <<'EOF'
#!/bin/sh
if [ "$1" = "--version" ]; then
	echo '0.68.0 (old)'
	exit 0
fi
echo 'unknown option: --track' >&2
exit 2
EOF
cat >"${TEST_ROOT}/newbin/fzf" <<'EOF'
#!/bin/sh
if [ "$1" = "--version" ]; then
	echo '0.76.0 (new)'
	exit 0
fi
if [ "${FAKE_FZF_REJECT:-0}" = "1" ]; then
	echo 'unknown option: --track' >&2
	exit 2
fi
printf 'used\n' >>"${FZF_MARKER}"
exit 130
EOF
cat >"${TEST_ROOT}/oldbin/mise" <<'EOF'
#!/bin/sh
if [ "$1" = "use" ]; then
	exit 0
fi
if [ "$1" = "which" ] && [ "$2" = "fzf" ]; then
	printf '%s\n' "${MISE_NEW_FZF}"
	exit 0
fi
exit 1
EOF
chmod +x "${TEST_ROOT}/oldbin/fzf" "${TEST_ROOT}/newbin/fzf" "${TEST_ROOT}/oldbin/mise"

export MISE_SHELL=bash
export MISE_NEW_FZF="${TEST_ROOT}/newbin/fzf"
export FZF_MARKER="${TEST_ROOT}/fzf-marker"

run_ins_game_menu() {
	env \
		PATH="${TEST_ROOT}/oldbin:${PATH}" \
		MISE_SHELL="${MISE_SHELL}" \
		MISE_NEW_FZF="${MISE_NEW_FZF}" \
		FZF_MARKER="${FZF_MARKER}" \
		"$@" \
		"${INS_BIN}" --no-color game menu
}

set +e
run_ins_game_menu >"${TEST_ROOT}/out" 2>"${TEST_ROOT}/err"
status=$?
set -e
if [[ ${status} -ne 0 ]]; then
	echo "Expected retried game menu to cancel cleanly, got status ${status}" >&2
	cat "${TEST_ROOT}/err" >&2
	exit 1
fi
if ! grep -q '^used$' "${FZF_MARKER}"; then
	echo "Retried process did not use the newer fzf" >&2
	cat "${TEST_ROOT}/err" >&2
	exit 1
fi
retries="$(grep -c 'Automatically retrying the command' "${TEST_ROOT}/err" || true)"
if [[ "${retries}" != "1" ]]; then
	echo "Expected exactly one retry, got ${retries}" >&2
	cat "${TEST_ROOT}/err" >&2
	exit 1
fi

# If the replacement fzf is still rejected, recovery must stop after one retry
# instead of restarting the game menu forever.
rm -f "${FZF_MARKER}"
set +e
run_ins_game_menu FAKE_FZF_REJECT=1 >"${TEST_ROOT}/out2" 2>"${TEST_ROOT}/err2"
status=$?
set -e
if [[ ${status} -ne 1 ]]; then
	echo "Expected a single failed retry to exit 1, got status ${status}" >&2
	cat "${TEST_ROOT}/err2" >&2
	exit 1
fi
retries="$(grep -c 'Automatically retrying the command' "${TEST_ROOT}/err2" || true)"
if [[ "${retries}" != "1" ]]; then
	echo "Expected exactly one retry on failure, got ${retries}" >&2
	cat "${TEST_ROOT}/err2" >&2
	exit 1
fi
if ! grep -q 'ERROR: Your fzf version is too old' "${TEST_ROOT}/err2"; then
	echo "Expected the old-fzf error banner after the retry failed" >&2
	cat "${TEST_ROOT}/err2" >&2
	exit 1
fi

# Steam shortcuts can launch with PATH=/usr/bin:/bin, where fzf is absent.
# Recovery must still find mise in ~/.local/bin and retry with its fzf.
mkdir -p "${HOME}/.local/bin" "${TEST_ROOT}/minbin"
cp "${TEST_ROOT}/oldbin/mise" "${HOME}/.local/bin/mise"
chmod +x "${HOME}/.local/bin/mise"
rm -f "${FZF_MARKER}"
set +e
env -u MISE_SHELL \
	PATH="${TEST_ROOT}/minbin" \
	MISE_NEW_FZF="${MISE_NEW_FZF}" \
	FZF_MARKER="${FZF_MARKER}" \
	"${INS_BIN}" --no-color game menu >"${TEST_ROOT}/out3" 2>"${TEST_ROOT}/err3"
status=$?
set -e
if [[ ${status} -ne 0 ]]; then
	echo "Expected minimal-PATH game menu to recover via mise, got status ${status}" >&2
	cat "${TEST_ROOT}/err3" >&2
	exit 1
fi
if ! grep -q '^used$' "${FZF_MARKER}"; then
	echo "Minimal-PATH game menu did not use mise's fzf" >&2
	cat "${TEST_ROOT}/err3" >&2
	exit 1
fi
retries="$(grep -c 'Automatically retrying the command' "${TEST_ROOT}/err3" || true)"
if [[ "${retries}" != "1" ]]; then
	echo "Expected exactly one minimal-PATH retry, got ${retries}" >&2
	cat "${TEST_ROOT}/err3" >&2
	exit 1
fi

echo "fzf recovery uses the newer binary and retries at most once"
