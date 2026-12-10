//! File validation utilities for launch command builder

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result as AnyResult, ensure};

/// Valid file extensions for Windows executables (umu-run)
pub const WINDOWS_EXTENSIONS: &[&str] = &["exe", "msi", "bat"];

/// Check if a file has a valid extension for a given emulator/launcher
pub fn has_valid_extension(path: &Path, valid_extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            let lower = ext.to_lowercase();
            valid_extensions.iter().any(|valid| *valid == lower)
        })
        .unwrap_or(false)
}

/// Get a human-readable list of valid extensions
pub fn format_valid_extensions(extensions: &[&str]) -> String {
    extensions
        .iter()
        .map(|ext| format!(".{}", ext))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Validate a game file for a given emulator/launcher.
///
/// Checks that the file exists, is a regular file, and has one of the
/// expected extensions for the given emulator.
pub fn validate_game_file(
    path: &Path,
    emulator_name: &str,
    valid_extensions: &[&str],
) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("File does not exist: {}", path.display()));
    }

    if !path.is_file() {
        return Err(format!("Path is not a file: {}", path.display()));
    }

    if !has_valid_extension(path, valid_extensions) {
        return Err(format!(
            "Invalid file type for {}. Expected: {}\nGot: {}",
            emulator_name,
            format_valid_extensions(valid_extensions),
            path.display()
        ));
    }

    Ok(())
}

pub(super) fn validate_chd(path: &Path) -> Result<(), String> {
    check_chd_structure(path)
        .map_err(|error| format!("Invalid CHD: {}\n\n{error:#}", path.display()))
}

fn check_chd_structure(path: &Path) -> AnyResult<()> {
    const V5_HEADER_LEN: usize = 124;
    const MAP_HEADER_LEN: usize = 16;

    let mut file = File::open(path).context("Could not open the disc image")?;
    let file_len = file.metadata()?.len();
    let mut header = [0; V5_HEADER_LEN];
    let (prefix, rest) = header.split_at_mut(16);
    file.read_exact(prefix)
        .context("Could not read the CHD header")?;
    ensure!(&prefix[..8] == b"MComprHD", "Missing the CHD signature");
    let header_len = u32::from_be_bytes(prefix[8..12].try_into()?);
    let version = u32::from_be_bytes(prefix[12..16].try_into()?);
    ensure!(
        (prefix.len() as u64..=file_len).contains(&u64::from(header_len)),
        "The CHD header length is outside the file"
    );
    if version != 5 {
        return Ok(());
    }

    ensure!(
        header_len as usize == V5_HEADER_LEN,
        "Incorrect header length for CHD version 5"
    );
    file.read_exact(rest)
        .context("Could not read the CHD version 5 header")?;
    // The compressed v5 map has its own header. Uncompressed images use a
    // different map layout.
    if header[16..32] == [0; 16] {
        return Ok(());
    }

    let map_offset = u64::from_be_bytes(header[40..48].try_into()?);
    ensure!(
        map_offset != 0,
        "The compressed CHD has no block map. The conversion may have been interrupted."
    );
    let map_bytes_available = file_len
        .checked_sub(map_offset)
        .filter(|&bytes| map_offset >= u64::from(header_len) && bytes >= MAP_HEADER_LEN as u64)
        .context("The CHD block-map header is outside the file")?;
    let mut map_header = [0; MAP_HEADER_LEN];
    file.seek(SeekFrom::Start(map_offset))?;
    file.read_exact(&mut map_header)
        .context("Could not read the CHD block-map header")?;
    let map_len = u64::from(u32::from_be_bytes(map_header[..4].try_into()?));
    ensure!(
        map_len > 0 && map_len <= map_bytes_available - MAP_HEADER_LEN as u64,
        "The CHD block map is empty or truncated"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_chd_requires_a_complete_block_map() -> AnyResult<()> {
        let file = tempfile::NamedTempFile::new()?;
        let mut chd = [0; 141];
        chd[..8].copy_from_slice(b"MComprHD");
        chd[8..12].copy_from_slice(&124_u32.to_be_bytes());
        chd[12..16].copy_from_slice(&5_u32.to_be_bytes());
        chd[16..20].copy_from_slice(b"lzma");
        std::fs::write(file.path(), chd)?;
        assert!(
            validate_chd(file.path())
                .unwrap_err()
                .contains("no block map")
        );

        chd[40..48].copy_from_slice(&u64::MAX.to_be_bytes());
        std::fs::write(file.path(), chd)?;
        assert!(
            validate_chd(file.path())
                .unwrap_err()
                .contains("outside the file")
        );

        chd[40..48].copy_from_slice(&124_u64.to_be_bytes());
        chd[124..128].copy_from_slice(&2_u32.to_be_bytes());
        std::fs::write(file.path(), chd)?;
        assert!(
            validate_chd(file.path())
                .unwrap_err()
                .contains("empty or truncated")
        );

        chd[124..128].copy_from_slice(&1_u32.to_be_bytes());
        std::fs::write(file.path(), chd)?;
        assert!(validate_chd(file.path()).is_ok());
        Ok(())
    }

    #[test]
    fn test_has_valid_extension() {
        assert!(has_valid_extension(
            Path::new("game.nsp"),
            crate::game::launch_command::EmulatorPlatform::Eden.extensions()
        ));
        assert!(has_valid_extension(
            Path::new("game.XCI"),
            crate::game::launch_command::EmulatorPlatform::Eden.extensions()
        ));
        assert!(!has_valid_extension(
            Path::new("game.iso"),
            crate::game::launch_command::EmulatorPlatform::Eden.extensions()
        ));

        assert!(has_valid_extension(
            Path::new("game.iso"),
            crate::game::launch_command::EmulatorPlatform::Dolphin.extensions()
        ));
        assert!(has_valid_extension(
            Path::new("game.wbfs"),
            crate::game::launch_command::EmulatorPlatform::Dolphin.extensions()
        ));
        assert!(!has_valid_extension(
            Path::new("game.nsp"),
            crate::game::launch_command::EmulatorPlatform::Dolphin.extensions()
        ));

        assert!(has_valid_extension(
            Path::new("game.exe"),
            WINDOWS_EXTENSIONS
        ));
        assert!(!has_valid_extension(
            Path::new("game.nsp"),
            WINDOWS_EXTENSIONS
        ));

        assert!(has_valid_extension(
            Path::new("game.3ds"),
            crate::game::launch_command::EmulatorPlatform::Azahar.extensions()
        ));
        assert!(has_valid_extension(
            Path::new("game.cia"),
            crate::game::launch_command::EmulatorPlatform::Azahar.extensions()
        ));
        assert!(!has_valid_extension(
            Path::new("game.iso"),
            crate::game::launch_command::EmulatorPlatform::Azahar.extensions()
        ));
    }

    #[test]
    fn test_format_valid_extensions() {
        assert_eq!(
            format_valid_extensions(&["nsp", "xci"]),
            ".nsp, .xci".to_string()
        );
    }
}
