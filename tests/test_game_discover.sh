#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

main() {
	setup_test_env
	trap cleanup_test_env EXIT

	local bin_dir="${TEST_ROOT}/bin"
	local epic_prefix="${HOME}/legendary"
	local install_dir="${epic_prefix}/drive_c/Program Files/Sable"
	local epic_save_dir="${epic_prefix}/drive_c/users/testuser/Documents/Sable"
	local epic_extra_save_dir="${epic_prefix}/drive_c/users/testuser/Documents/Bonus Epic Save"
	local unmatched_install_dir="${epic_prefix}/drive_c/Program Files/NoSaveGame"
	local steam_root="${HOME}/.local/share/Steam"
	local steam_prefix="${steam_root}/steamapps/compatdata/12345/pfx"
	local steam_save_dir="${steam_prefix}/drive_c/users/steamuser/Documents/Test Steam Game"
	local wine_prefix="${HOME}/.wine"
	local wine_save_dir="${wine_prefix}/drive_c/users/testuser/Documents/Test Wine Game"
	mkdir -p "${bin_dir}" "${install_dir}" "${unmatched_install_dir}"
	export PATH="${bin_dir}:${PATH}"

	touch "${install_dir}/Sable.exe"
	touch "${unmatched_install_dir}/NoSaveGame.exe"
	mkdir -p "${epic_save_dir}" "${epic_extra_save_dir}" "${steam_save_dir}" "${wine_save_dir}" "${steam_root}/steamapps" "${XDG_CACHE_HOME}/instant"
	echo "save" >"${epic_save_dir}/slot1.sav"
	echo "save" >"${epic_extra_save_dir}/profile1.sav"
	echo "save" >"${steam_save_dir}/save1.sav"
	echo "save" >"${wine_save_dir}/profile1.sav"
	mkdir -p "${HOME}/.config/PCSX2/memcards" "${HOME}/.var/app/net.pcsx2.PCSX2/config/PCSX2/memcards"
	echo "card" >"${HOME}/.config/PCSX2/memcards/Native.PS2"
	mkdir -p "${HOME}/.config/PCSX2/memcards/Folder.ps2"
	echo "card" >"${HOME}/.var/app/net.pcsx2.PCSX2/config/PCSX2/memcards/Flatpak.ps2"
	mkdir -p "${HOME}/roms/native" "${HOME}/roms/flatpak" "${HOME}/.config/PCSX2/inis" "${HOME}/.var/app/net.pcsx2.PCSX2/config/PCSX2/inis"
	touch "${HOME}/roms/native/Native.iso" "${HOME}/roms/native/Folder.iso" "${HOME}/roms/flatpak/Flatpak.chd"
	printf '[GameList]\nPaths = %s\n' "${HOME}/roms/native" >"${HOME}/.config/PCSX2/inis/PCSX2.ini"
	printf '[GameList]\nPaths = %s\n' "${HOME}/roms/flatpak" >"${HOME}/.var/app/net.pcsx2.PCSX2/config/PCSX2/inis/PCSX2.ini"

	cat >"${XDG_CACHE_HOME}/instant/ludusavi-manifest.yaml" <<'EOF'
"Sable":
  files:
    "<winDocuments>/Sable":
      tags:
        - save
      when:
        - os: windows
"Bonus Epic Save":
  files:
    "<winDocuments>/Bonus Epic Save":
      tags:
        - save
      when:
        - os: windows
"Test Steam Game":
  files:
    "<winDocuments>/Test Steam Game":
      tags:
        - save
      when:
        - os: windows
"Test Wine Game":
  files:
    "<winDocuments>/Test Wine Game":
      tags:
        - save
      when:
        - os: windows
EOF

	cat >"${steam_root}/steamapps/libraryfolders.vdf" <<EOF
"libraryfolders"
{
  "0"
  {
    "path" "${steam_root}"
  }
}
EOF

	cat >"${steam_root}/steamapps/appmanifest_12345.acf" <<'EOF'
"AppState"
{
  "appid" "12345"
  "name" "Test Steam Game"
}
EOF

	cat >"${bin_dir}/legendary" <<EOF
#!/usr/bin/env sh
set -eu
if [ "\${1:-}" = "list-installed" ] && [ "\${2:-}" = "--json" ]; then
	cat <<'JSON'
[{
  "app_name": "9b48cbb1a0cf4a73b87ccbf4cde04b26",
  "install_path": "${install_dir}",
  "title": "Sable",
  "executable": "Sable.exe",
  "launch_parameters": ""
},
{
  "app_name": "nosavegame",
  "install_path": "${unmatched_install_dir}",
  "title": "NoSaveGame",
  "executable": "NoSaveGame.exe",
  "launch_parameters": ""
}]
JSON
else
	exit 1
fi
EOF
	chmod +x "${bin_dir}/legendary"

	local discover_json
	discover_json="$(ins --output json game discover)"
	echo "${discover_json}" | jq -e '
		.code == "game.discover" and
		(.data.count | tonumber) >= 1 and
		(.data.games | map(select(.name == "Sable" and .platform_short == "Epic" and .save_path == "'"${epic_save_dir}"'")) | length) == 1 and
		(.data.games | map(select(.name == "Bonus Epic Save" and .platform_short == "Epic" and .save_path == "'"${epic_extra_save_dir}"'")) | length) == 1 and
		(.data.games | map(select(.name == "NoSaveGame" and .platform_short == "Epic")) | length) == 0
	' >/dev/null

	local epic_only_json
	epic_only_json="$(ins --output json game discover --source epic)"
	echo "${epic_only_json}" | jq -e '
		.code == "game.discover" and
		(.data.games | length) == 2 and
		(.data.games | map(select(.name == "Sable" and .platform_short == "Epic" and .save_path == "'"${epic_save_dir}"'")) | length) == 1 and
		(.data.games | map(select(.name == "Bonus Epic Save" and .platform_short == "Epic" and .save_path == "'"${epic_extra_save_dir}"'")) | length) == 1
	' >/dev/null

	local steam_only_json
	steam_only_json="$(ins --output json game discover --source steam)"
	echo "${steam_only_json}" | jq -e '
		.code == "game.discover" and
		(.data.games | map(select(.name == "Test Steam Game" and .platform_short == "Steam" and .launch_hint.kind == "steam" and .launch_hint.app_id == 12345)) | length) == 1
	' >/dev/null

	local wine_only_json
	wine_only_json="$(ins --output json game discover --source wine)"
	echo "${wine_only_json}" | jq -e '
		.code == "game.discover" and
		(.data.games | map(select(.name == "Test Wine Game" and .platform_short == "Wine" and .launch_hint.kind == "wine" and .launch_hint.prefix == "'"${wine_prefix}"'")) | length) == 1
	' >/dev/null

	local ps2_json
	ps2_json="$(ins --output json game discover --source ps2)"
	echo "${ps2_json}" | jq -e '
		(.data.games | length) == 3 and
        (.data.games | all(.save_path == null)) and
        (.data.games | map(select(.name == "Folder" and (.game_path | endswith("/Folder.iso")))) | length) == 1 and
		(.data.games | map(select(.name == "Native" and .launch_hint.platform == "pcsx2" and .launch_hint.source == "native" and .launch_hint.game != null)) | length) == 1 and
		(.data.games | map(select(.name == "Flatpak" and .launch_hint.platform == "pcsx2" and .launch_hint.source == "flatpak")) | length) == 1
	' >/dev/null

	local config_dir="${XDG_CONFIG_HOME}/instant/games"
	mkdir -p "${config_dir}"
	cat >"${config_dir}/games.toml" <<EOF
repo = '${TEST_ROOT}/repo'

[[games]]
name = 'Sable'
EOF
	: >"${config_dir}/installations.toml"

	local menu_output
	menu_output="$(ins game discover --menu --source epic)"
	assert_output_contains "${menu_output}" "Sable (Epic)"
	assert_output_contains "${menu_output}" "[added]"

	local hidden_menu
	hidden_menu="$(ins game discover --menu --source epic --hide-existing)"
	if grep -Fq "Sable (Epic)" <<<"${hidden_menu}"; then
		echo "Hide-existing kept an already tracked game" >&2
		return 1
	fi
	assert_output_contains "${hidden_menu}" "Bonus Epic Save (Epic)"

	echo "Game discovery CLI succeeded"
}

main "$@"
