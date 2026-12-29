//! 备份：每份一个文件夹，里面是存档和 info.json。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const INFO: &str = "info.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Manual,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Info {
    file: String,
    created: DateTime<Local>,
    kind: Kind,
    note: String,
    sha256: String,
}

#[derive(Debug, Clone)]
pub struct Backup {
    pub dir: PathBuf,
    pub file: String,
    pub created: DateTime<Local>,
    pub kind: Kind,
    pub note: String,
    sha256: String,
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 把 `bytes`（`save` 的当前内容）存成一份新备份，写完再读回来核对。
pub fn create(root: &Path, save: &Path, bytes: &[u8], kind: Kind, note: &str) -> Result<Backup> {
    let file = save
        .file_name()
        .context("存档路径无效")?
        .to_string_lossy()
        .into_owned();
    let created = Local::now();
    fs::create_dir_all(root).with_context(|| format!("无法创建备份目录 {}", root.display()))?;
    let stamp = created.format("%Y%m%d-%H%M%S").to_string();
    // create_dir 遇到同名会失败，所以同一秒的两份备份不会互相覆盖。
    let dir = (0..100)
        .map(|i| {
            root.join(if i == 0 {
                stamp.clone()
            } else {
                format!("{stamp}-{i}")
            })
        })
        .find(|d| fs::create_dir(d).is_ok())
        .context("无法创建备份文件夹")?;
    let info = Info {
        file,
        created,
        kind,
        note: note.trim().to_owned(),
        sha256: sha256(bytes),
    };
    fs::write(dir.join(&info.file), bytes).context("写入备份失败")?;
    fs::write(dir.join(INFO), serde_json::to_vec_pretty(&info)?).context("写入备份信息失败")?;
    let backup = Backup::new(dir, info);
    backup.read()?;
    Ok(backup)
}

/// 列出某个存档的全部备份，最新的在前。读不懂的文件夹会跳过。
pub fn list(root: &Path, save: &Path) -> Vec<Backup> {
    let mut out: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let info = serde_json::from_slice(&fs::read(e.path().join(INFO)).ok()?).ok()?;
            Some(Backup::new(e.path(), info))
        })
        .filter(|b| {
            save.file_name()
                .is_some_and(|n| n.to_string_lossy() == b.file)
        })
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.created));
    out
}

impl Backup {
    fn new(dir: PathBuf, info: Info) -> Self {
        let Info {
            file,
            created,
            kind,
            note,
            sha256,
        } = info;
        Self {
            dir,
            file,
            created,
            kind,
            note,
            sha256,
        }
    }

    /// 读取备份的存档，并核对它没有损坏。
    pub fn read(&self) -> Result<Vec<u8>> {
        let bytes = fs::read(self.dir.join(&self.file)).context("读不到备份里的存档")?;
        ensure!(
            sha256(&bytes) == self.sha256,
            "备份文件已损坏，和当时保存的内容不一致"
        );
        Ok(bytes)
    }

    /// 只删自己写的两个文件，文件夹里有别的东西就保留文件夹。
    pub fn delete(&self) -> Result<()> {
        fs::remove_file(self.dir.join(&self.file)).context("删除备份失败")?;
        fs::remove_file(self.dir.join(INFO)).context("删除备份信息失败")?;
        let _ = fs::remove_dir(&self.dir);
        Ok(())
    }
}
