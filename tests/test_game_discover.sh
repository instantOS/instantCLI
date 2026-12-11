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

	local eden_save="${HOME}/.local/share/eden/nand/user/save/0000000000000000/profile/0100000000001000"
	local lichii_saves="${XDG_DATA_HOME}/lichii/nand/user/save"
	local lichii_account_save="${lichii_saves}/account/profile/0100000000001000/0"
	local lichii_device_save="${lichii_saves}/device/0100000000002000/0"
	local lichii_legacy_save="${lichii_saves}/0000000000000000/profile/0100000000003000"
	local lichii_rom_dir="${HOME}/Switch ROMs"
	local lichii_rom="${lichii_rom_dir}/Test Switch Game [0100000000001000].nsz"
	mkdir -p "${eden_save}" "${lichii_account_save}" "${lichii_device_save}" "${lichii_legacy_save}" \
		"${lichii_saves}/0000000000000000/profile/0100000000001000" \
		"${XDG_CONFIG_HOME}/lichii" "${lichii_rom_dir}"
	touch "${lichii_rom}"
	printf '[Paths]\ngamedirs\\1\\path = "%s"\ngamedirs\\size = 1\n' "${lichii_rom_dir}" >"${XDG_CONFIG_HOME}/lichii/qt-config.ini"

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

	echo "${discover_json}" | jq -e '
		[.data.games[] | select(.launch_hint.platform == "lichii")] | length == 3
	' >/dev/null

	local lichii_json
	lichii_json="$(ins --output json game discover --source lichii)"
	echo "${lichii_json}" | jq -e --arg account "${lichii_account_save}" \
		--arg device "${lichii_device_save}" --arg legacy "${lichii_legacy_save}" --arg rom "${lichii_rom}" '
		(.data.games | length) == 3 and
		(.data.games | all(.launch_hint.platform == "lichii")) and
		any(.data.games[]; .save_path == $account and .name == "Test Switch Game" and .launch_hint.game == $rom) and
		any(.data.games[]; .save_path == $device and .launch_hint.game == null) and
		any(.data.games[]; .save_path == $legacy and .launch_hint.game == null)
	' >/dev/null

	local eden_json
	eden_json="$(ins --output json game discover --source eden)"
	echo "${eden_json}" | jq -e --arg save "${eden_save}" '
		(.data.games | length) == 1 and
		any(.data.games[]; .save_path == $save and .launch_hint.platform == "eden")
	' >/dev/null

	local config_dir="${XDG_CONFIG_HOME}/instant/games"
	mkdir -p "${config_dir}"
	cat >"${config_dir}/games.toml" <<EOF
repo = '${TEST_ROOT}/repo'

[[games]]
name = 'Sable'
EOF

	local menu_output
	menu_output="$(ins game discover --menu --source epic --hide-existing)"
	assert_output_contains "${menu_output}" "Sable (Epic)"

	cat >"${config_dir}/installations.toml" <<EOF
[[installations]]
game_name = 'Sable'
save_path = '${epic_save_dir}'
EOF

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
