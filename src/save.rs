//! 读取和修改存档内容。只处理内存里的数据，不碰文件。

use std::collections::HashSet;
use std::io::Cursor;

use anyhow::{Context, Result, bail, ensure};
use uesave::{
    FGuid, Float, MapEntry, Properties, Property, PropertyKey, PropertyTagDataPartial,
    PropertyTagPartial, Save, StructType, StructValue, ValueVec,
};

use crate::catalog::{BLANK_CORE, Overclock, WEAPONS, Weapon};

pub const MAX_CORES: u32 = 999;

const SCHEMATICS: &str = "SchematicSave";
const FORGED: &str = "ForgedSchematics";
const PENDING: &str = "OwnedSchematics";
const RESOURCES: &str = "Resources";

pub struct SaveFile {
    save: Save,
}

/// 一次解锁涉及的内容。
#[derive(Default)]
pub struct UnlockPlan {
    /// 每把武器要加的超频。
    pub added: Vec<(&'static Weapon, Vec<&'static Overclock>)>,
    /// 因为没拥有而跳过、但还有超频可加的武器。
    pub skipped: Vec<&'static Weapon>,
}

impl UnlockPlan {
    pub fn count(&self) -> usize {
        self.added.iter().map(|(_, ocs)| ocs.len()).sum()
    }
}

impl SaveFile {
    /// 解析存档。原样写回后必须和输入逐字节相同，否则拒绝处理。
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let save = Save::read(&mut Cursor::new(bytes))
            .map_err(|e| anyhow::anyhow!("无法解析存档：{e}"))?;
        ensure!(
            save.root.save_game_type == "/Script/FSD.FSDSaveGame",
            "这不是《Deep Rock Galactic》的玩家存档"
        );
        let file = Self { save };
        ensure!(
            file.write_unchecked()? == bytes,
            "这份存档无法原样还原，可能是游戏更新了格式。为安全起见不做修改"
        );
        Ok(file)
    }

    /// 生成修改后的存档，并重新解析一遍确认内容无误。
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let bytes = self.write_unchecked()?;
        let again = Self::parse(&bytes).context("修改后的存档没有通过检查")?;
        ensure!(again.save == self.save, "修改后的存档内容不一致");
        Ok(bytes)
    }

    fn write_unchecked(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.save
            .write(&mut out)
            .map_err(|e| anyhow::anyhow!("无法生成存档：{e}"))?;
        Ok(out)
    }

    pub fn cores(&self) -> Result<u32> {
        let entry = self.resources()?.iter().find(|e| is_core(e));
        Ok(match entry.map(|e| &e.value) {
            Some(Property::Float(Float(v))) => v.max(0.0) as u32,
            Some(_) => bail!("空白核心的数据格式不对"),
            None => 0,
        })
    }

    pub fn set_cores(&mut self, count: u32) -> Result<()> {
        ensure!(count <= MAX_CORES, "空白核心最多 {MAX_CORES} 个");
        self.cores()?;
        let value = Property::Float(Float(count as f32));
        let Some(Property::Map(entries)) = child_mut(&mut self.save.root.properties, RESOURCES)
            .and_then(|p| get_mut(p, "OwnedResources"))
        else {
            bail!("存档里没有资源数据");
        };
        match entries.iter_mut().find(|e| is_core(e)) {
            Some(entry) => entry.value = value,
            None => entries.push(MapEntry {
                key: Property::Struct(StructValue::Guid(*BLANK_CORE)),
                value,
            }),
        }
        Ok(())
    }

    fn resources(&self) -> Result<&Vec<MapEntry>> {
        match child(&self.save.root.properties, RESOURCES).and_then(|p| get(p, "OwnedResources")) {
            Some(Property::Map(entries)) => Ok(entries),
            _ => bail!("存档里没有资源数据"),
        }
    }

    pub fn owns(&self, weapon: &Weapon) -> bool {
        weapon.starter || guids(get(&self.save.root.properties, "OwnedItems")).contains(&weapon.id)
    }

    /// 已经锻造、待锻造或正等待领取的超频。
    pub fn known_schematics(&self) -> HashSet<FGuid> {
        let Some(s) = child(&self.save.root.properties, SCHEMATICS) else {
            return HashSet::new();
        };
        let mut known: HashSet<_> = guids(get(s, FORGED))
            .into_iter()
            .chain(guids(get(s, PENDING)))
            .collect();
        if let Some(Property::Struct(StructValue::Guid(id))) = get(s, "PendingReward") {
            known.insert(*id);
        }
        known
    }

    /// 计算解锁会加什么，不修改存档。
    pub fn plan_unlock(&self, include_unowned: bool) -> UnlockPlan {
        let known = self.known_schematics();
        let mut plan = UnlockPlan::default();
        for weapon in WEAPONS.iter() {
            let missing: Vec<_> = weapon
                .overclocks
                .iter()
                .filter(|o| !known.contains(&o.id))
                .collect();
            if missing.is_empty() {
                continue;
            }
            if include_unowned || self.owns(weapon) {
                plan.added.push((weapon, missing));
            } else {
                plan.skipped.push(weapon);
            }
        }
        plan
    }

    /// 把计划里的超频加入待锻造。
    pub fn unlock(&mut self, plan: &UnlockPlan) -> Result<()> {
        let new = plan
            .added
            .iter()
            .flat_map(|(_, ocs)| ocs)
            .map(|o| StructValue::Guid(o.id));
        let Some(s) = child_mut(&mut self.save.root.properties, SCHEMATICS) else {
            bail!("存档里还没有超频数据。请先在游戏里获得一个超频，再使用解锁");
        };
        if get(s, PENDING).is_none() {
            // 没有待锻造物品时，游戏不会保存这个列表，要按游戏的顺序补上。
            let after_forged = s.0.get_index_of(&PropertyKey::from(FORGED)).map(|i| i + 1);
            let at = after_forged
                .or_else(|| s.0.get_index_of(&PropertyKey::from("SkinFixupCounter")))
                .unwrap_or(s.0.len());
            s.0.shift_insert(
                at,
                PENDING.into(),
                Property::Array(ValueVec::Struct(vec![])),
            );
            self.save.schemas.record(
                format!("{SCHEMATICS}.{PENDING}"),
                PropertyTagPartial {
                    id: None,
                    data: PropertyTagDataPartial::Array(Box::new(PropertyTagDataPartial::Struct {
                        struct_type: StructType::Guid,
                        id: FGuid::nil(),
                    })),
                },
            );
        }
        let s = child_mut(&mut self.save.root.properties, SCHEMATICS).unwrap();
        match get_mut(s, PENDING) {
            Some(Property::Array(ValueVec::Struct(list))) => list.extend(new),
            _ => bail!("待锻造列表的数据格式不对"),
        }
        Ok(())
    }
}

fn is_core(entry: &MapEntry) -> bool {
    matches!(&entry.key, Property::Struct(StructValue::Guid(id)) if *id == *BLANK_CORE)
}

fn get<'a>(props: &'a Properties, name: &str) -> Option<&'a Property> {
    props.0.get(&PropertyKey::from(name))
}

fn get_mut<'a>(props: &'a mut Properties, name: &str) -> Option<&'a mut Property> {
    props.0.get_mut(&PropertyKey::from(name))
}

fn child<'a>(props: &'a Properties, name: &str) -> Option<&'a Properties> {
    match get(props, name) {
        Some(Property::Struct(StructValue::Struct(p))) => Some(p),
        _ => None,
    }
}

fn child_mut<'a>(props: &'a mut Properties, name: &str) -> Option<&'a mut Properties> {
    match get_mut(props, name) {
        Some(Property::Struct(StructValue::Struct(p))) => Some(p),
        _ => None,
    }
}

fn guids(prop: Option<&Property>) -> Vec<FGuid> {
    match prop {
        Some(Property::Array(ValueVec::Struct(list))) => list
            .iter()
            .filter_map(|v| match v {
                StructValue::Guid(id) => Some(*id),
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}
