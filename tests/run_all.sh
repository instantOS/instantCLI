#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

source "${SCRIPT_DIR}/helpers.sh"
prepare_ins_binary

export INS_BIN
export INS_PREPARED

# Every test owns an isolated HOME/XDG tree, so they can run concurrently.
# Default to a modest number of workers: the slowest tests are dominated by
# waiting for restic, and oversubscribing only adds scheduling noise.
jobs="${TESTS_JOBS:-}"
if [[ -z "${jobs}" ]]; then
	jobs="$(nproc 2>/dev/null || echo 1)"
	if ((jobs > 8)); then
		jobs=8
	fi
fi
if ! [[ "${jobs}" =~ ^[1-9][0-9]*$ ]]; then
	echo "TESTS_JOBS must be a positive integer, got '${jobs}'" >&2
	exit 2
fi

log_dir="$(mktemp -d)"
cleanup() {
	rm -rf "${log_dir}"
}
trap cleanup EXIT

declare -A test_names=() test_starts=()
status=0
passed=0
failed=0
suite_start="$(date +%s%N)"

finish_one() {
	local finished_pid rc name start end elapsed_ms
	# Bash 5.1+ reports which job finished, so tests can be started in a
	# fixed order while their output still appears as they complete.
	if wait -n -p finished_pid; then
		rc=0
	else
		rc=$?
	fi
	name="${test_names[${finished_pid}]}"
	start="${test_starts[${finished_pid}]}"
	unset "test_names[${finished_pid}]" "test_starts[${finished_pid}]"

	end="$(date +%s%N)"
	elapsed_ms=$(((end - start) / 1000000))
	printf '=== %s (%d ms) ===\n' "${name}" "${elapsed_ms}"
	cat "${log_dir}/${name}.log"
	if ((rc == 0)); then
		passed=$((passed + 1))
		echo "✓ ${name} passed"
	else
		failed=$((failed + 1))
		status=1
		echo "✗ ${name} failed (exit ${rc})"
	fi
	echo
}

tests=()
for test_script in "${SCRIPT_DIR}"/test_*.sh; do
	[[ -x "${test_script}" ]] || continue
	tests+=("${test_script}")
done

printf 'Running %d shell tests with %d jobs\n\n' "${#tests[@]}" "${jobs}"

for test_script in "${tests[@]}"; do
	while ((${#test_names[@]} >= jobs)); do
		finish_one
	done

	name="$(basename "${test_script}")"
	"${test_script}" >"${log_dir}/${name}.log" 2>&1 &
	test_names[$!]="${name}"
	test_starts[$!]="$(date +%s%N)"
done

while ((${#test_names[@]} > 0)); do
	finish_one
done

suite_end="$(date +%s%N)"
suite_ms=$(((suite_end - suite_start) / 1000000))
printf '%d passed, %d failed in %d.%03ds (jobs=%d)\n' \
	"${passed}" "${failed}" "$((suite_ms / 1000))" "$((suite_ms % 1000))" "${jobs}"

exit "${status}"
