#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

# Helper function to assert JSON field value
assert_json_field() {
	local json="$1"
	local field="$2"
	local expected="$3"

	# Filter out warning lines and extract the last JSON line
	local clean_json
	clean_json="$(echo "${json}" | grep -v '^warning:' | tail -1)"

	local actual
	actual="$(echo "${clean_json}" | jq -r "${field}")"

	if [[ "${actual}" != "${expected}" ]]; then
		echo "Expected JSON field ${field} to be: ${expected}" >&2
		echo "Actual value: ${actual}" >&2
		echo "Full JSON output:" >&2
		echo "${json}" >&2
		return 1
	fi
}

# Helper function to assert JSON field contains value
assert_json_field_contains() {
	local json="$1"
	local field="$2"
	local expected="$3"

	local actual
	actual="$(echo "${json}" | jq -r "${field}")"

	if ! grep -Fq -- "${expected}" <<<"${actual}"; then
		echo "Expected JSON field ${field} to contain: ${expected}" >&2
		echo "Actual value: ${actual}" >&2
		echo "Full JSON output:" >&2
		echo "${json}" >&2
		return 1
	fi
}

main() {
	setup_test_env
	trap cleanup_test_env EXIT

	local repo_dir="${TEST_ROOT}/dotrepo"
	create_sample_dot_repo "${repo_dir}" "basic-test"
	mkdir -p "${repo_dir}/extras/.ssh"
	cat >"${repo_dir}/extras/.ssh/config" <<'EOF'
Host example
  HostName example.com
EOF
	cat >"${repo_dir}/instantdots.toml" <<'EOF'
name = "basic-test"
description = "Sample repository for tests"
dots_dirs = ["dots", "extras"]
EOF
	(cd "${repo_dir}" && git add . >/dev/null && git commit -qm "Add inactive ssh config")

	local repo_url="file://${repo_dir}"

	# Test dot repo list JSON output (empty initially)
	echo "Testing empty repo list JSON output..."
	local empty_list_json
	empty_list_json="$(ins --output json dot repo list 2>/dev/null)"
	assert_json_field "${empty_list_json}" ".data.count" "0"
	assert_json_field "${empty_list_json}" ".data.repos" "[]"

	# Clone repository
	echo "Cloning repository..."
	ins dot repo clone "${repo_url}" --name basic-test >/dev/null 2>&1

	# Test dot repo list JSON output (after adding repo)
	echo "Testing repo list JSON output after adding repo..."
	local repo_list_json
	repo_list_json="$(ins --output json dot repo list 2>/dev/null)"
	assert_json_field "${repo_list_json}" ".data.count" "1"
	assert_json_field "${repo_list_json}" ".data.repos[0].name" "basic-test"
	assert_json_field "${repo_list_json}" ".data.repos[0].enabled" "true"
	assert_json_field "${repo_list_json}" ".data.repos[0].external" "false"
	assert_json_field "${repo_list_json}" ".data.repos[0].active_subdirectories[0]" "dots"
	assert_json_field "${repo_list_json}" ".data.repos[0].active_subdirectories | length" "1"

	# Test dot status JSON output (before apply)
	echo "Testing dot status JSON output before apply..."
	local status_json
	status_json="$(ins --output json dot status 2>/dev/null)"
	assert_json_field "${status_json}" ".data.total_files" "2"
	assert_json_field "${status_json}" ".data.modified_count" "0"
	assert_json_field "${status_json}" ".data.outdated_count" "0"
	assert_json_field "${status_json}" ".data.clean_count" "2" # Files are already applied (clean) due to auto-apply during 'dot repo clone'

	# Apply dotfiles
	echo "Applying dotfiles..."
	ins dot apply >/dev/null 2>&1

	# Test dot status JSON output (after apply)
	echo "Testing dot status JSON output after apply..."
	local applied_status_json
	applied_status_json="$(ins --output json dot status 2>/dev/null)"
	assert_json_field "${applied_status_json}" ".data.total_files" "2"
	assert_json_field "${applied_status_json}" ".data.clean_count" "2"
	assert_json_field "${applied_status_json}" ".data.modified_count" "0"
	assert_json_field "${applied_status_json}" ".data.outdated_count" "0"

	# Verify actual file contents
	echo "Verifying file contents..."
	assert_file_equals "${HOME}/.config/instanttest/config.txt" "test configuration content"
	assert_file_equals "${HOME}/.config/instanttest/settings.conf" "another config file"

	# Test individual file status JSON output
	echo "Testing individual file status JSON output..."
	local file_status_json
	file_status_json="$(ins --output json dot status .config/instanttest/config.txt 2>/dev/null)"
	assert_json_field "${file_status_json}" ".data.tracked" "true"
	assert_json_field "${file_status_json}" ".data.repo" "basic-test"
	assert_json_field "${file_status_json}" ".data.dotfile_dir" "dots"

	# Test directory status JSON output
	echo "Testing directory status JSON output..."
	local dir_status_json
	dir_status_json="$(ins --output json dot status .config/instanttest 2>/dev/null)"
	assert_json_field "${dir_status_json}" ".data.tracked" "true"
	assert_json_field "${dir_status_json}" ".data.type" "directory"
	assert_json_field "${dir_status_json}" ".data.total_files" "2"
	assert_json_field "${dir_status_json}" ".data.clean_count" "2"
	assert_json_field "${dir_status_json}" ".data.clean_files" "[]"

	local all_dir_status_json
	all_dir_status_json="$(ins --output json dot status .config/instanttest --all 2>/dev/null)"
	assert_json_field "${all_dir_status_json}" ".data.clean_files | length" "2"
	assert_json_field_contains "${all_dir_status_json}" ".data.clean_files[].path" "~/.config/instanttest/config.txt"
	assert_json_field_contains "${all_dir_status_json}" ".data.clean_files[].path" "~/.config/instanttest/settings.conf"

	# Test merge hint for a dotfile that exists only in an inactive subdir
	echo "Testing inactive subdir hint for dot merge..."
	mkdir -p "${HOME}/.ssh"
	local inactive_merge_output
	inactive_merge_output="$(ins dot merge .ssh 2>&1)"
	assert_output_contains "${inactive_merge_output}" "No tracked dotfiles found at ~/.ssh"
	assert_output_contains "${inactive_merge_output}" "Found a matching source in inactive subdir 'basic-test:extras'"
	assert_output_contains "${inactive_merge_output}" "ins dot repo subdirs enable basic-test extras"

	# Clone an external repository without instantdots.toml
	echo "Testing external repository UX..."
	local external_repo_dir="${TEST_ROOT}/external-dotrepo"
	mkdir -p "${external_repo_dir}/.config/externaltest"
	(cd "${external_repo_dir}" && git init -q)
	(cd "${external_repo_dir}" && git config user.email "tests@example.com" && git config user.name "InstantCLI Tests")
	echo "external configuration content" >"${external_repo_dir}/.config/externaltest/config.txt"
	(cd "${external_repo_dir}" && git add . >/dev/null && git commit -qm "Initial commit" && git branch -m main >/dev/null)

	local external_clone_output
	external_clone_output="$(ins dot repo clone "file://${external_repo_dir}" --name external-test 2>&1)"
	assert_output_contains "${external_clone_output}" "Detected external dotfile repository"
	assert_output_contains "${external_clone_output}" "Uses fixed layout rooted at '.'"
	assert_output_contains "${external_clone_output}" "Root-owned dotfiles are not supported because '_root' directories cannot be created."
	assert_file_equals "${HOME}/.config/externaltest/config.txt" "external configuration content"

	local external_list_json
	external_list_json="$(ins --output json dot repo list 2>/dev/null)"
	assert_json_field "${external_list_json}" ".data.count" "2"
	assert_json_field "${external_list_json}" '.data.repos[] | select(.name == "external-test") | .external' "true"

	local external_list_text
	external_list_text="$(ins dot repo list)"
	assert_output_contains "${external_list_text}" "[external]"

	local external_info_text
	external_info_text="$(ins dot repo info external-test)"
	assert_output_contains "${external_info_text}" "External (Yadm/Stow compatible)"
	assert_output_contains "${external_info_text}" "Fixed layout: uses repository root '.'"
	assert_output_contains "${external_info_text}" "external repos cannot create '_root' directories"

	echo "✓ All JSON output tests passed"
	echo "✓ Basic dot apply flow succeeded"
}

main "$@"
