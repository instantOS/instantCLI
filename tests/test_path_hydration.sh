#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

setup_test_env
trap cleanup_test_env EXIT
unset APPIMAGE TERMINAL

mkdir -p "${HOME}/.local/bin" "${TEST_ROOT}/misebin" "${TEST_ROOT}/minbin"
export MISE_PATHS="${TEST_ROOT}/misebin"
export MISE_MARKER="${TEST_ROOT}/mise-called"
export FZF_MARKER="${TEST_ROOT}/fzf-used"

cat >"${HOME}/.local/bin/mise" <<'SCRIPT'
#!/bin/sh
if [ "$1" = "env" ] && [ "$2" = "--paths" ]; then
	: >"${MISE_MARKER}"
	printf '%s\n' "${MISE_PATHS}"
	exit 0
fi
exit 1
SCRIPT
cat >"${TEST_ROOT}/misebin/fzf" <<'SCRIPT'
#!/bin/sh
if [ "$1" = "--version" ]; then
	echo '0.76.0 (test)'
	exit 0
fi
printf 'used\n' >>"${FZF_MARKER}"
exit 130
SCRIPT
chmod +x "${HOME}/.local/bin/mise" "${TEST_ROOT}/misebin/fzf"

# Steam shortcuts start with PATH=/usr/bin:/bin. The binary itself must hydrate
# PATH from mise so fzf and other MISE-managed utilities are available.
set +e
env -u APPIMAGE -u MISE_SHELL \
	PATH="${TEST_ROOT}/minbin" \
	MISE_PATHS="${MISE_PATHS}" \
	MISE_MARKER="${MISE_MARKER}" \
	FZF_MARKER="${FZF_MARKER}" \
	"${INS_BIN}" --no-color game menu >"${TEST_ROOT}/out" 2>"${TEST_ROOT}/err"
status=$?
set -e
if [[ ${status} -ne 0 ]]; then
	echo "Expected hydrated minimal-PATH game menu to cancel cleanly, got status ${status}" >&2
	cat "${TEST_ROOT}/err" >&2
	exit 1
fi
[[ -f "${MISE_MARKER}" ]]
[[ "$(cat "${FZF_MARKER}")" = "used" ]]
if grep -q 'Automatically retrying the command' "${TEST_ROOT}/err"; then
	echo "PATH hydration should avoid the fzf spawn-failure retry" >&2
	cat "${TEST_ROOT}/err" >&2
	exit 1
fi

echo "minimal PATH is hydrated from mise at startup"
