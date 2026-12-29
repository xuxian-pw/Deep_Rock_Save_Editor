//! 武器和超频清单，由 tools/build_catalog.py 从游戏文件生成。

use std::sync::LazyLock;

use serde::{Deserialize, Deserializer};
use uesave::FGuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dwarf {
    Driller,
    Engineer,
    Gunner,
    Scout,
}

impl Dwarf {
    pub fn zh(self) -> &'static str {
        match self {
            Dwarf::Driller => "钻机手",
            Dwarf::Engineer => "工程师",
            Dwarf::Gunner => "枪手",
            Dwarf::Scout => "侦察兵",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Overclock {
    #[serde(deserialize_with = "guid")]
    pub id: FGuid,
    pub zh: String,
    pub en: String,
}

#[derive(Debug, Deserialize)]
pub struct Weapon {
    #[serde(deserialize_with = "guid")]
    pub id: FGuid,
    pub zh: String,
    pub en: String,
    pub dwarf: Dwarf,
    /// 职业自带的武器，不会出现在存档的 OwnedItems 里。
    pub starter: bool,
    pub overclocks: Vec<Overclock>,
}

pub static WEAPONS: LazyLock<Vec<Weapon>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/catalog.json")).expect("内置清单损坏")
});

/// 空白矩阵核心（RES_BlankSchematic）。
pub static BLANK_CORE: LazyLock<FGuid> =
    LazyLock::new(|| guid_from_hex("a10cb2853871fb499ac854a1cde2202c").unwrap());

/// 把存档里的 16 个字节（十六进制）转成 GUID。
pub fn guid_from_hex(hex: &str) -> Option<FGuid> {
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let part = |i: usize| {
        u32::from_str_radix(&hex[i * 8..i * 8 + 8], 16)
            .ok()
            .map(u32::swap_bytes)
    };
    Some(FGuid::new(part(0)?, part(1)?, part(2)?, part(3)?))
}

fn guid<'de, D: Deserializer<'de>>(d: D) -> Result<FGuid, D::Error> {
    let s = String::deserialize(d)?;
    guid_from_hex(&s).ok_or_else(|| serde::de::Error::custom(format!("无效的 ID: {s}")))
}
