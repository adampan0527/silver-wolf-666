//! One-time non-destructive migration of local app data from the legacy
//! `dev.star-rail-simulator.desktop` directory to `dev.silver-wolf-666.desktop`.

use std::fs;
use std::io;
use std::path::Path;

const LEGACY_APP_IDENTIFIER: &str = "dev.star-rail-simulator.desktop";
const MIGRATION_MARKER: &str = ".migrated-from-star-rail-simulator";
const USER_DATA_SENTINELS: &[&str] = &[
    "accounts.json",
    "profiles.sqlite",
    "enemy-formations.sqlite",
    "accounts",
    "relic-exports",
];

/// Copies legacy local app data into `new_dir` once if `new_dir` has no user data yet.
/// Never deletes the legacy directory so rollback remains safe.
pub(crate) fn migrate_legacy_data_dir(new_dir: &Path) -> io::Result<bool> {
    let Some(parent) = new_dir.parent() else {
        return Ok(false);
    };
    let legacy_dir = parent.join(LEGACY_APP_IDENTIFIER);
    if legacy_dir == new_dir || !legacy_dir.is_dir() {
        return Ok(false);
    }
    if new_dir.join(MIGRATION_MARKER).exists() || has_existing_user_data(new_dir) {
        return Ok(false);
    }
    fs::create_dir_all(new_dir)?;
    copy_dir_contents(&legacy_dir, new_dir)?;
    fs::write(new_dir.join(MIGRATION_MARKER), b"migrated\n")?;
    Ok(true)
}

fn has_existing_user_data(dir: &Path) -> bool {
    USER_DATA_SENTINELS
        .iter()
        .any(|entry| dir.join(entry).exists())
}

fn copy_dir_contents(src: &Path, dst: &Path) -> io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        if name.to_string_lossy().ends_with(".tmp") {
            continue;
        }
        let target = dst.join(&name);
        if file_type.is_dir() {
            fs::create_dir_all(&target)?;
            copy_dir_contents(&entry.path(), &target)?;
        } else if file_type.is_file() && !target.exists() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_tests::TestData;

    #[test]
    fn migrates_nested_legacy_files_once_without_deleting_source() {
        let root = TestData::new();
        let legacy = root.path().join(LEGACY_APP_IDENTIFIER);
        let target = root.path().join("dev.silver-wolf-666.desktop");
        fs::create_dir_all(legacy.join("accounts").join("10001")).unwrap();
        fs::write(legacy.join("profiles.sqlite"), b"db-bytes").unwrap();
        fs::write(
            legacy.join("accounts").join("10001").join("meta.json"),
            b"{}",
        )
        .unwrap();
        fs::write(legacy.join("ignore.tmp"), b"temp").unwrap();

        assert!(migrate_legacy_data_dir(&target).unwrap());
        assert_eq!(
            fs::read(target.join("profiles.sqlite")).unwrap(),
            b"db-bytes"
        );
        assert_eq!(
            fs::read(target.join("accounts").join("10001").join("meta.json")).unwrap(),
            b"{}"
        );
        assert!(!target.join("ignore.tmp").exists());
        assert!(target.join(MIGRATION_MARKER).exists());
        assert!(legacy.join("profiles.sqlite").exists());

        // Second invocation is idempotent and performs no copy.
        assert!(!migrate_legacy_data_dir(&target).unwrap());
    }

    #[test]
    fn skips_migration_when_target_already_has_user_data() {
        let root = TestData::new();
        let legacy = root.path().join(LEGACY_APP_IDENTIFIER);
        let target = root.path().join("dev.silver-wolf-666.desktop");
        fs::create_dir_all(&legacy).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(legacy.join("profiles.sqlite"), b"old").unwrap();
        fs::write(target.join("profiles.sqlite"), b"new").unwrap();

        assert!(!migrate_legacy_data_dir(&target).unwrap());
        assert_eq!(fs::read(target.join("profiles.sqlite")).unwrap(), b"new");
    }

    #[test]
    fn skips_migration_when_legacy_directory_is_absent() {
        let root = TestData::new();
        let target = root.path().join("dev.silver-wolf-666.desktop");
        assert!(!migrate_legacy_data_dir(&target).unwrap());
        assert!(!target.exists());
    }
}
