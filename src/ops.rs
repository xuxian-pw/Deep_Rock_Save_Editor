//! 会改动真实存档的操作。每一步都先检查游戏，再备份，最后写入。

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use crate::backup::{self, Backup, Kind};
use crate::save::SaveFile;

/// 检查游戏是否在运行。测试时可以替换。
pub type GameCheck<'a> = &'a dyn Fn() -> bool;

fn ensure_closed(running: GameCheck) -> Result<()> {
    if running() {
        bail!("游戏正在运行，或无法确认它已经退出。请完全退出游戏后再试");
    }
    Ok(())
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("读不到存档 {}", path.display()))
}

/// 修改存档：读取最新内容 → 修改并检查 → 备份 → 写入。
pub fn edit(
    path: &Path,
    backups: &Path,
    running: GameCheck,
    note: &str,
    change: impl FnOnce(&mut SaveFile) -> Result<()>,
) -> Result<()> {
    ensure_closed(running)?;
    let old = read(path)?;
    let mut save = SaveFile::parse(&old)?;
    change(&mut save)?;
    let new = save.to_bytes()?;
    if new == old {
        return Ok(());
    }
    backup::create(backups, path, &old, Kind::Auto, note)?;
    replace(path, &old, &new, running)
}

/// 还原备份。当前存档会先另存一份备份。
pub fn restore(path: &Path, backups: &Path, running: GameCheck, target: &Backup) -> Result<()> {
    ensure_closed(running)?;
    let new = target.read()?;
    SaveFile::parse(&new).context("备份里的存档没有通过检查")?;
    let old = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::write(path, &new).context("写入存档失败")?;
            return Ok(());
        }
        Err(e) => return Err(e).context("读不到当前存档"),
    };
    backup::create(backups, path, &old, Kind::Auto, "还原备份前")?;
    replace(path, &old, &new, running)
}

/// 先写临时文件并核对，再一次性替换，避免留下写到一半的存档。
fn replace(path: &Path, old: &[u8], new: &[u8], running: GameCheck) -> Result<()> {
    let tmp = path.with_extension("sav.tmp");
    let result = (|| {
        let mut f = File::create(&tmp).context("无法写入存档目录")?;
        f.write_all(new)
            .and_then(|_| f.sync_all())
            .context("写入临时文件失败")?;
        drop(f);
        ensure!(fs::read(&tmp)? == new, "临时文件核对失败");
        ensure_closed(running)?;
        ensure!(read(path)? == old, "存档刚刚被其他程序改动了，请重试");
        fs::rename(&tmp, path).context("替换存档失败")
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
