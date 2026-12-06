#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

if ! command -v fzf >/dev/null 2>&1; then
	echo "Skipping game setup menu test because fzf is not installed."
	exit 0
fi
if ! command -v restic >/dev/null 2>&1; then
	echo "Skipping game setup menu test because restic is not installed."
	exit 0
fi

setup_test_env
trap cleanup_test_env EXIT
export INS_BIN
python3 "${SCRIPT_DIR}/test_game_setup_menu.py"
