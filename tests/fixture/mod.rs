//! 按游戏的格式拼一份最小的存档。

pub const CORE: &str = "a10cb2853871fb499ac854a1cde2202c";
pub const COSMETIC: &str = "1fc76a1b1306a64cb12cc19d65b67b4a";

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn text(s: &str) -> Vec<u8> {
    [&(s.len() as i32 + 1).to_le_bytes()[..], s.as_bytes(), &[0]].concat()
}
fn prop(name: &str, ty: &str, extra: &[u8], body: &[u8]) -> Vec<u8> {
    [
        &text(name)[..],
        &text(ty),
        &(body.len() as u64).to_le_bytes(),
        extra,
        &[0],
        body,
    ]
    .concat()
}
fn guid_array(name: &str, ids: &[&str]) -> Vec<u8> {
    let data: Vec<u8> = ids.iter().flat_map(|i| hex(i)).collect();
    let inner = prop(
        name,
        "StructProperty",
        &[&text("Guid")[..], &[0; 16]].concat(),
        &data,
    );
    prop(
        name,
        "ArrayProperty",
        &text("StructProperty"),
        &[&(ids.len() as i32).to_le_bytes()[..], &inner].concat(),
    )
}
fn structure(name: &str, ty: &str, fields: &[Vec<u8>]) -> Vec<u8> {
    prop(
        name,
        "StructProperty",
        &[&text(ty)[..], &[0; 16]].concat(),
        &[fields.concat(), text("None")].concat(),
    )
}

pub struct Fixture {
    pub forged: Option<Vec<&'static str>>,
    pub pending: Option<Vec<&'static str>>,
    pub schematics: bool,
    pub owned: Vec<&'static str>,
    pub resources: Vec<(&'static str, f32)>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            forged: Some(vec![]),
            pending: Some(vec![COSMETIC]),
            schematics: true,
            owned: vec![],
            resources: vec![(CORE, 0.0)],
        }
    }
}

impl Fixture {
    pub fn build(&self) -> Vec<u8> {
        let mut out = b"GVAS".to_vec();
        out.extend(2i32.to_le_bytes());
        out.extend(522i32.to_le_bytes());
        for v in [4u16, 27, 2] {
            out.extend(v.to_le_bytes());
        }
        out.extend(0u32.to_le_bytes());
        out.extend(text("main"));
        out.extend(3i32.to_le_bytes());
        out.extend(0i32.to_le_bytes());
        out.extend(text("/Script/FSD.FSDSaveGame"));
        out.extend(prop(
            "VersionNumber",
            "IntProperty",
            &[],
            &7i32.to_le_bytes(),
        ));
        if self.schematics {
            let mut fields = vec![];
            fields.extend(
                self.forged
                    .as_ref()
                    .map(|v| guid_array("ForgedSchematics", v)),
            );
            fields.extend(
                self.pending
                    .as_ref()
                    .map(|v| guid_array("OwnedSchematics", v)),
            );
            fields.push(prop(
                "SkinFixupCounter",
                "IntProperty",
                &[],
                &4i32.to_le_bytes(),
            ));
            out.extend(structure("SchematicSave", "SchematicSave", &fields));
        }
        if !self.owned.is_empty() {
            out.extend(guid_array("OwnedItems", &self.owned));
        }
        let mut map = [
            0i32.to_le_bytes(),
            (self.resources.len() as i32).to_le_bytes(),
        ]
        .concat();
        for (id, v) in &self.resources {
            map.extend(hex(id));
            map.extend(v.to_le_bytes());
        }
        let types = [text("StructProperty"), text("FloatProperty")].concat();
        out.extend(structure(
            "Resources",
            "ResourcesSave",
            &[prop("OwnedResources", "MapProperty", &types, &map)],
        ));
        out.extend(text("None"));
        out.extend(0i32.to_le_bytes());
        out
    }
}
