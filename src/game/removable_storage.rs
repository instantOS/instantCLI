use std::path::Path;

use anyhow::{Context, Result, ensure};

use super::ownership::normalized_path;

/// Desktop automounters put volumes beneath these roots. A leftover directory
/// can still exist after unmounting, so check the mount table for the save path.
pub(super) fn ensure_available(path: &Path) -> Result<()> {
    let path = normalized_path(path)?;
    let Some(media_root) = [Path::new("/run/media"), Path::new("/media")]
        .into_iter()
        .find(|root| path.starts_with(root))
    else {
        return Ok(());
    };

    let mounts = std::fs::read("/proc/self/mountinfo").context("Reading mounted filesystems")?;
    ensure!(
        has_media_mount(&path, media_root, &mounts),
        "Save storage is not mounted for {}. Mount the drive and retry.",
        path.display()
    );
    Ok(())
}

fn has_media_mount(path: &Path, media_root: &Path, mounts: &[u8]) -> bool {
    mounts.split(|&byte| byte == b'\n').any(|line| {
        // The fifth mountinfo field is the mount point, with whitespace and
        // backslashes escaped. Compare whole paths so sibling names stay distinct.
        let Some(field) = line.split(|&byte| byte == b' ').nth(4) else {
            return false;
        };
        path.ancestors()
            .take_while(|ancestor| *ancestor != media_root)
            .any(|ancestor| mount_field_matches(ancestor, field))
    })
}

fn mount_field_matches(path: &Path, mut field: &[u8]) -> bool {
    for byte in path.as_os_str().as_encoded_bytes() {
        let encoded: &[u8] = match byte {
            b' ' => b"\\040",
            b'\t' => b"\\011",
            b'\n' => b"\\012",
            b'\\' => b"\\134",
            byte => std::slice::from_ref(byte),
        };
        let Some(rest) = field.strip_prefix(encoded) else {
            return false;
        };
        field = rest;
    }
    field.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removable_save_path_requires_a_covering_mount_below_media_root() {
        let root = Path::new("/run/media");
        let path = Path::new("/run/media/player/Game Disk/saves/slot");
        let unrelated = b"1 0 8:1 / / rw - ext4 /dev/root rw\n\
                          2 1 0:5 / /run/media rw - tmpfs tmpfs rw\n\
                          3 2 8:2 / /run/media/player/Game\\040Disk2 rw - ext4 /dev/other rw\n\
                          4 2 8:3 / /run/media/player/Game\\040Disk/games rw - ext4 /dev/games rw\n";
        assert!(!has_media_mount(path, root, unrelated));
        let covering = b"5 2 8:4 / /run/media/player/Game\\040Disk rw - ext4 /dev/saves rw\n";
        assert!(has_media_mount(path, root, covering));
    }
}
