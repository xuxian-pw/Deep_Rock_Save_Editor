//! 用合成的小存档测试。设置 DRG_TEST_SAVES=<目录> 时，还会用里面的真实存档（只读）。

use std::cell::Cell;
use std::fs;

use drg_save_editor::backup::{self, Kind};
use drg_save_editor::catalog::WEAPONS;
use drg_save_editor::ops;
use drg_save_editor::save::SaveFile;

mod fixture;
use fixture::{CORE, COSMETIC, Fixture};

fn catalog_json() -> Vec<serde_json::Value> {
    serde_json::from_str(include_str!("../data/catalog.json")).unwrap()
}

/// 从目录里取一把武器的（ID, 第一个超频 ID），'static 方便写进 Fixture。
fn weapon_ids(en: &str) -> (&'static str, &'static str) {
    let w = catalog_json().into_iter().find(|w| w["en"] == en).unwrap();
    let leak = |v: &serde_json::Value| -> &'static str { v.as_str().unwrap().to_owned().leak() };
    (leak(&w["id"]), leak(&w["overclocks"][0]["id"]))
}

#[test]
fn catalog_is_complete() {
    assert_eq!(WEAPONS.len(), 24);
    assert_eq!(
        WEAPONS.iter().map(|w| w.overclocks.len()).sum::<usize>(),
        182
    );
    assert_eq!(WEAPONS.iter().filter(|w| w.starter).count(), 8);
}

#[test]
fn unlocks_only_owned_weapons_by_default() {
    let (cryo, cryo_oc) = weapon_ids("Cryo Cannon");
    let (_, smg_oc) = weapon_ids("\"Stubby\" Voltaic SMG");
    let bytes = Fixture {
        owned: vec![cryo],
        forged: Some(vec![cryo_oc, smg_oc]),
        ..Default::default()
    }
    .build();
    let mut save = SaveFile::parse(&bytes).unwrap();
    let plan = save.plan_unlock(false);
    // 8 把自带武器 + 1 把买来的。
    assert_eq!(plan.added.len(), 9);
    assert_eq!(plan.skipped.len(), 15);
    // 已锻造的不会重复加。
    let (_, ocs) = plan
        .added
        .iter()
        .find(|(w, _)| w.en == "Cryo Cannon")
        .unwrap();
    assert_eq!(ocs.len(), 6);

    save.unlock(&plan).unwrap();
    let again = SaveFile::parse(&save.to_bytes().unwrap()).unwrap();
    // 原有的 3 个（两个已锻造、一个外观）都还在。
    assert_eq!(again.known_schematics().len(), plan.count() + 3);
    assert_eq!(again.plan_unlock(false).count(), 0);
}

#[test]
fn can_include_unowned_weapons() {
    let mut save = SaveFile::parse(&Fixture::default().build()).unwrap();
    let plan = save.plan_unlock(true);
    assert_eq!((plan.count(), plan.skipped.len()), (182, 0));
    save.unlock(&plan).unwrap();
    assert_eq!(
        SaveFile::parse(&save.to_bytes().unwrap())
            .unwrap()
            .known_schematics()
            .len(),
        183
    );
}

/// 补出来的列表必须和游戏自己写的格式逐字节相同。
#[test]
fn creates_missing_pending_list_like_the_game_does() {
    for forged in [Some(vec![COSMETIC]), None] {
        let mut save = SaveFile::parse(
            &Fixture {
                forged: forged.clone(),
                pending: None,
                ..Default::default()
            }
            .build(),
        )
        .unwrap();
        let plan = save.plan_unlock(true);
        save.unlock(&plan).unwrap();
        let ids: Vec<&'static str> = catalog_json()
            .iter()
            .flat_map(|w| w["overclocks"].as_array().unwrap().clone())
            .map(|o| &*o["id"].as_str().unwrap().to_owned().leak())
            .collect();
        let expected = Fixture {
            forged,
            pending: Some(ids),
            ..Default::default()
        }
        .build();
        assert!(save.to_bytes().unwrap() == expected);
    }
}

#[test]
fn refuses_saves_without_overclock_data() {
    let mut save = SaveFile::parse(
        &Fixture {
            schematics: false,
            ..Default::default()
        }
        .build(),
    )
    .unwrap();
    let plan = save.plan_unlock(false);
    assert!(
        save.unlock(&plan)
            .unwrap_err()
            .to_string()
            .contains("先在游戏里获得一个超频")
    );
}

#[test]
fn sets_cores_whether_or_not_the_entry_exists() {
    const OTHER: &str = "af0dc4fe8361bb48b32c92cc97e21de7";
    for resources in [vec![(OTHER, 5.0), (CORE, 2.0)], vec![(OTHER, 5.0)]] {
        let mut save = SaveFile::parse(
            &Fixture {
                resources,
                ..Default::default()
            }
            .build(),
        )
        .unwrap();
        save.set_cores(12).unwrap();
        let expected = Fixture {
            resources: vec![(OTHER, 5.0), (CORE, 12.0)],
            ..Default::default()
        }
        .build();
        assert!(save.to_bytes().unwrap() == expected);
        assert!(save.set_cores(1000).is_err());
    }
}

#[test]
fn rejects_damaged_or_foreign_files() {
    let good = Fixture::default().build();
    assert!(SaveFile::parse(&good[..good.len() / 2]).is_err());
    assert!(SaveFile::parse(b"not a save").is_err());
}

#[test]
fn edit_backs_up_first_and_restore_brings_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("1_Player.sav"), dir.path().join("backups"));
    let original = Fixture::default().build();
    fs::write(&path, &original).unwrap();
    let closed = || false;

    ops::edit(&path, &backups, &closed, "改核心", |s| s.set_cores(5)).unwrap();
    assert_eq!(
        SaveFile::parse(&fs::read(&path).unwrap())
            .unwrap()
            .cores()
            .unwrap(),
        5
    );
    let list = backup::list(&backups, &path);
    assert_eq!(
        (list.len(), list[0].kind, list[0].note.as_str()),
        (1, Kind::Auto, "改核心")
    );
    assert!(list[0].read().unwrap() == original);

    ops::restore(&path, &backups, &closed, &list[0]).unwrap();
    assert!(fs::read(&path).unwrap() == original);
    let list = backup::list(&backups, &path);
    assert_eq!(list.len(), 2, "还原前也要备份");
    assert_eq!(
        SaveFile::parse(&list[0].read().unwrap())
            .unwrap()
            .cores()
            .unwrap(),
        5
    );
    assert!(!dir.path().join("1_Player.sav.tmp").exists());

    // 没有实际变化时不写入，也不产生备份。
    ops::edit(&path, &backups, &closed, "", |s| s.set_cores(0)).unwrap();
    assert_eq!(backup::list(&backups, &path).len(), 2);
}

#[test]
fn never_writes_while_the_game_runs() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("1_Player.sav"), dir.path().join("backups"));
    let original = Fixture::default().build();
    fs::write(&path, &original).unwrap();
    let saved = backup::create(&backups, &path, &original, Kind::Manual, "").unwrap();

    assert!(ops::edit(&path, &backups, &|| true, "", |s| s.set_cores(5)).is_err());
    assert!(ops::restore(&path, &backups, &|| true, &saved).is_err());
    // 备份之后、替换之前才启动游戏，也要停下。
    let calls = Cell::new(0);
    let starts_late = || calls.replace(calls.get() + 1) > 0;
    assert!(ops::edit(&path, &backups, &starts_late, "", |s| s.set_cores(5)).is_err());
    assert!(fs::read(&path).unwrap() == original);
    assert!(!dir.path().join("1_Player.sav.tmp").exists());
}

#[test]
fn refuses_to_restore_a_damaged_backup() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("1_Player.sav"), dir.path().join("backups"));
    let original = Fixture::default().build();
    fs::write(&path, &original).unwrap();
    let saved = backup::create(&backups, &path, &original, Kind::Manual, "").unwrap();
    fs::write(saved.dir.join(&saved.file), b"broken").unwrap();
    assert!(ops::restore(&path, &backups, &|| false, &saved).is_err());
    assert!(fs::read(&path).unwrap() == original);
}

#[test]
fn backups_do_not_overwrite_each_other_and_delete_only_themselves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("1_Player.sav");
    let a = backup::create(dir.path(), &path, b"a", Kind::Manual, "甲").unwrap();
    let b = backup::create(dir.path(), &path, b"b", Kind::Manual, "乙").unwrap();
    assert_ne!(a.dir, b.dir);
    a.delete().unwrap();
    assert!(!a.dir.exists());
    assert_eq!(b.read().unwrap(), b"b");
}

#[test]
fn real_saves_survive_every_edit() {
    let Ok(dir) = std::env::var("DRG_TEST_SAVES") else {
        return;
    };
    let mut tested = 0;
    for file in fs::read_dir(dir).unwrap().flatten() {
        let Ok(mut save) = SaveFile::parse(&fs::read(file.path()).unwrap_or_default()) else {
            continue;
        };
        let before = save.known_schematics();
        let plan = save.plan_unlock(true);
        save.set_cores(7).unwrap();
        save.unlock(&plan).unwrap();
        let after = SaveFile::parse(&save.to_bytes().unwrap()).unwrap();
        assert_eq!(after.cores().unwrap(), 7);
        assert_eq!(after.known_schematics().len(), before.len() + plan.count());
        assert!(before.is_subset(&after.known_schematics()));
        tested += 1;
    }
    assert!(tested > 0);
    println!("真实存档: {tested}");
}
