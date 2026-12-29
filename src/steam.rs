//! 查找 Steam 版存档，以及检查游戏是否在运行。

use std::fs;
use std::path::{Path, PathBuf};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const SAVE_DIR: &str = r"steamapps\common\Deep Rock Galactic\FSD\Saved\SaveGames";

/// 所有 Steam 库里的玩家存档，最近修改的在前。
pub fn find_saves() -> Vec<PathBuf> {
    let Ok(steam) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .and_then(|k| k.get_value::<String, _>("SteamPath"))
    else {
        return vec![];
    };
    let vdf = fs::read_to_string(Path::new(&steam).join(r"steamapps\libraryfolders.vdf"))
        .unwrap_or_default();
    let mut dirs = library_paths(&vdf);
    dirs.push(steam.into());

    let mut saves: Vec<PathBuf> = vec![];
    for file in dirs
        .iter()
        .filter_map(|d| fs::read_dir(d.join(SAVE_DIR)).ok())
        .flatten()
        .flatten()
    {
        let path = file.path();
        // Steam 主目录通常也在库列表里，写法可能不同，所以按实际路径去重。
        let same = |p: &PathBuf| fs::canonicalize(p).ok() == fs::canonicalize(&path).ok();
        if is_player_save(&path) && !saves.iter().any(same) {
            saves.push(path);
        }
    }
    saves.sort_by_key(|p| std::cmp::Reverse(fs::metadata(p).and_then(|m| m.modified()).ok()));
    saves
}

/// 主存档叫 `<SteamID>_Player.sav`，游戏自己的备份不算。
pub fn is_player_save(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix("_Player.sav"))
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

fn library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix("\"path\"")?
                .trim()
                .strip_prefix('"')?
                .strip_suffix('"')
        })
        .map(|p| p.replace(r"\\", r"\").into())
        .collect()
}

/// 查不到进程列表时返回 true：宁可拒绝写入，也不冒险。
pub fn game_running() -> bool {
    let Ok(mut sys) = System::new_with_specifics(RefreshKind::nothing()) else {
        return true;
    };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    sys.processes().is_empty()
        || sys.processes().values().any(|p| {
            let name = p.name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("fsd-win") || name == "fsd.exe"
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_library_folders() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Steam Library\"\n\t\t\"label\"\t\t\"\"\n\t}\n}";
        assert_eq!(library_paths(vdf), [PathBuf::from(r"D:\Steam Library")]);
    }

    #[test]
    fn only_accepts_main_player_saves() {
        assert!(is_player_save(Path::new(
            r"C:\x\76561190000000000_Player.sav"
        )));
        for name in [
            "76561190000000000_Backup_0.sav",
            "76561190000000000_Player_ExternalBackup_1.sav",
            "_Player.sav",
            "BP_X_Player.sav",
        ] {
            assert!(!is_player_save(Path::new(name)), "{name}");
        }
    }
}
