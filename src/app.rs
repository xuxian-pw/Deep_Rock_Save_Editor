use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use drg_save_editor::backup::{self, Backup, Kind};
use drg_save_editor::catalog::{Dwarf, Overclock, WEAPONS, Weapon};
use drg_save_editor::save::{MAX_CORES, SaveFile, UnlockPlan};
use drg_save_editor::{ops, steam};
use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, Label, Layout, RichText, Sense, vec2,
};
use uesave::FGuid;

use crate::Options;

const GREEN: Color32 = Color32::from_rgb(86, 150, 92);
const GRAY: Color32 = Color32::from_gray(45);
const DIM: Color32 = Color32::from_gray(135);
const CORNER: CornerRadius = CornerRadius::same(2);
const ROW: f32 = 28.0;
const CLOUD_HINT: &str = "如果提示云存档冲突，请选择本地存档。";
const POLL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Edit,
    Backups,
}

/// 备份列表里等待再次确认的操作。
#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    Restore,
    Delete,
}

struct Loaded {
    save: SaveFile,
    cores: u32,
    /// 每把武器还缺哪些超频，包括没拥有的武器。
    missing: UnlockPlan,
}

impl Loaded {
    fn missing(&self, weapon: &Weapon) -> &[&'static Overclock] {
        find(&self.missing, weapon)
    }
}

pub struct App {
    /// 检查游戏是否在运行，测试时可以替换。
    game: fn() -> bool,
    options: Options,
    backup_root: PathBuf,
    saves: Vec<PathBuf>,
    selected: Option<PathBuf>,
    /// 当前存档的内容，或者读不了的原因。
    loaded: Option<Result<Loaded, String>>,
    modified: Option<SystemTime>,
    backups: Vec<Backup>,
    running: bool,
    polled: Instant,
    page: Page,
    /// 打开了开关、等待写入的武器。
    unlock: HashSet<FGuid>,
    /// 改过但还没写入的空白核心数量。
    cores: Option<u32>,
    /// 刚才解锁的内容，继续显示在列表里。
    unlocked: UnlockPlan,
    note: String,
    confirm: Option<(Confirm, PathBuf)>,
    /// 上一次操作的结果，显示在底部。
    status: Option<Result<String, String>>,
}

impl App {
    pub fn new(ctx: &egui::Context, options: Options) -> Self {
        install_style(ctx);
        install_chinese_font(ctx);
        Self::with_game_check(options, steam::game_running)
    }

    fn with_game_check(options: Options, game: fn() -> bool) -> Self {
        let backup_root = options.backups.clone().unwrap_or_else(default_backup_root);
        let saves = match &options.save {
            Some(path) => vec![path.clone()],
            None => steam::find_saves(),
        };
        let mut app = Self {
            game,
            options,
            backup_root,
            selected: saves.first().cloned(),
            saves,
            loaded: None,
            modified: None,
            backups: vec![],
            running: game(),
            polled: Instant::now(),
            page: Page::Edit,
            unlock: HashSet::new(),
            cores: None,
            unlocked: UnlockPlan::default(),
            note: String::new(),
            confirm: None,
            status: None,
        };
        app.reload();
        app
    }

    fn reload(&mut self) {
        self.modified = self.modified_now();
        self.loaded = self.selected.as_ref().map(|path| {
            let load = || {
                let save = SaveFile::parse(&ops::read(path)?)?;
                let cores = save.cores()?;
                let missing = save.plan_unlock(true);
                anyhow::Ok(Loaded {
                    save,
                    cores,
                    missing,
                })
            };
            load().map_err(|e| format!("{e:#}"))
        });
        self.backups = self
            .selected
            .as_ref()
            .map(|p| backup::list(&self.backup_root, p))
            .unwrap_or_default();
    }

    /// 丢掉还没写入的改动和上次的解锁结果。
    fn reset_edits(&mut self) {
        self.unlock.clear();
        self.cores = None;
        self.unlocked = UnlockPlan::default();
    }

    fn select(&mut self, path: PathBuf) {
        if !steam::is_player_save(&path) {
            self.status = Some(Err(
                "请选择名字像 7656119…_Player.sav 的文件。带 Backup 的是游戏自己的备份。".into(),
            ));
            return;
        }
        if !self.saves.contains(&path) {
            self.saves.push(path.clone());
        }
        self.selected = Some(path);
        self.status = None;
        self.confirm = None;
        self.reset_edits();
        self.reload();
    }

    fn modified_now(&self) -> Option<SystemTime> {
        std::fs::metadata(self.selected.as_ref()?)
            .and_then(|m| m.modified())
            .ok()
    }

    /// 定期检查游戏是否在运行，以及存档有没有被游戏改过。
    fn poll(&mut self) {
        if self.polled.elapsed() < POLL {
            return;
        }
        self.running = (self.game)();
        self.polled = Instant::now();
        if self.modified_now() != self.modified {
            self.reload();
        }
    }

    /// 执行一个操作，结果显示在底部。返回是否成功。
    fn run(&mut self, action: impl FnOnce(&Self, &Path) -> Result<String>) -> bool {
        let Some(path) = self.selected.clone() else {
            return false;
        };
        let result = action(self, &path).map_err(|e| format!("{e:#}"));
        let ok = result.is_ok();
        self.status = Some(result);
        self.reload();
        ok
    }

    /// 这把武器的开关能不能动：还有超频可加，并且已经拥有。
    fn can_unlock(&self, loaded: &Loaded, weapon: &Weapon) -> bool {
        !loaded.missing(weapon).is_empty()
            && (self.options.test_unowned || loaded.save.owns(weapon))
    }

    /// 从存档还缺的超频里，挑出打开了开关的武器。
    fn wanted(&self, save: &SaveFile) -> UnlockPlan {
        let mut plan = save.plan_unlock(self.options.test_unowned);
        plan.added.retain(|(w, _)| self.unlock.contains(&w.id));
        plan
    }

    /// 还没写入的改动，用一句话说明。没有改动时是 None。
    fn pending(&self) -> Option<String> {
        let Some(Ok(l)) = &self.loaded else {
            return None;
        };
        let count = self.wanted(&l.save).count();
        let mut parts = vec![];
        if count > 0 {
            parts.push(format!("解锁 {count} 个超频"));
        }
        if let Some(cores) = self.cores {
            parts.push(format!("空白核心 {} → {cores}", l.cores));
        }
        (!parts.is_empty()).then(|| parts.join("，"))
    }

    /// 一次写入全部改动，所以只产生一份备份。
    fn write(&mut self) {
        // 存档可能刚被改过，所以按最新内容重新计算，并展示实际写入的结果。
        let mut unlocked = UnlockPlan::default();
        let ok = self.run(|app, path| {
            ops::edit(path, &app.backup_root, &app.game, "修改存档前", |s| {
                if let Some(cores) = app.cores {
                    s.set_cores(cores)?;
                }
                unlocked = app.wanted(s);
                if unlocked.count() > 0 {
                    s.unlock(&unlocked)?;
                }
                Ok(())
            })?;
            let done = match unlocked.count() {
                0 => "已写入。".to_owned(),
                n => format!("解锁了 {n} 个超频。"),
            };
            Ok(format!("{done}{CLOUD_HINT}"))
        });
        if ok {
            self.reset_edits();
            self.unlocked = unlocked;
        }
    }

    fn new_backup(&mut self) {
        let note = std::mem::take(&mut self.note);
        self.run(|app, path| {
            let bytes = ops::read(path)?;
            backup::create(&app.backup_root, path, &bytes, Kind::Manual, note.trim())?;
            Ok("已备份。".into())
        });
    }

    fn confirmed(&mut self, action: Confirm, b: &Backup) {
        let ok = self.run(|app, path| match action {
            Confirm::Restore => {
                ops::restore(path, &app.backup_root, &app.game, b)?;
                Ok(format!("已还原到 {}。{CLOUD_HINT}", time(b)))
            }
            Confirm::Delete => b.delete().map(|_| "备份已删除。".into()),
        });
        if ok && action == Confirm::Restore {
            self.reset_edits();
        }
    }

    /// 顶部：选择存档。
    fn save_line(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let label = ui.label("存档");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("选择文件").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("玩家存档", &["sav"])
                        .pick_file()
                {
                    self.select(path);
                }
                let current = self
                    .selected
                    .as_deref()
                    .map_or("没有存档".into(), file_name);
                let mut chosen = None;
                egui::ComboBox::from_id_salt("save")
                    .width(ui.available_width())
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for path in &self.saves {
                            let selected = self.selected.as_ref() == Some(path);
                            if ui.selectable_label(selected, file_name(path)).clicked() {
                                chosen = Some(path.clone());
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
                if let Some(path) = chosen {
                    self.select(path);
                }
            });
        });
    }

    /// 页签，右边是这一页的输入框。
    fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (page, name) in [(Page::Edit, "修改存档"), (Page::Backups, "备份与还原")] {
                if ui.selectable_label(self.page == page, name).clicked() {
                    self.page = page;
                    self.confirm = None;
                    self.status = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| match self.page {
                Page::Edit => self.edit_inputs(ui),
                Page::Backups => {
                    let new = ui.button("新建备份").clicked();
                    let input = egui::TextEdit::singleline(&mut self.note)
                        .hint_text("备注（可以不填）")
                        .desired_width(240.0);
                    let entered =
                        ui.add(input).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if new || entered {
                        self.new_backup();
                    }
                }
            });
        });
    }

    fn edit_inputs(&mut self, ui: &mut egui::Ui) {
        let Some(Ok(l)) = &self.loaded else {
            return;
        };
        let available: HashSet<_> = WEAPONS
            .iter()
            .filter(|w| self.can_unlock(l, w))
            .map(|w| w.id)
            .collect();
        let all = !available.is_empty() && available.is_subset(&self.unlock);
        let text = if all { "全部取消" } else { "全部解锁" };
        if ui
            .add_enabled(!available.is_empty(), Button::new(text))
            .clicked()
        {
            self.unlock = if all { HashSet::new() } else { available };
            self.status = None;
        }
        ui.add_space(12.0);
        let mut cores = self.cores.unwrap_or(l.cores);
        let input = egui::DragValue::new(&mut cores)
            .range(0..=MAX_CORES)
            .clamp_existing_to_range(false)
            .speed(0.2);
        let response = ui.add_sized([56.0, ui.spacing().interact_size.y], input);
        let label = ui.label("空白核心");
        let response = response
            .labelled_by(label.id)
            .on_hover_text(format!("点一下输入数量，最多 {MAX_CORES}"));
        if response.changed() {
            self.cores = (cores != l.cores).then_some(cores);
            self.status = None;
        }
    }

    fn weapon_list(&mut self, ui: &mut egui::Ui) {
        let Some(Ok(l)) = &self.loaded else {
            return;
        };
        let mut weapons: Vec<&Weapon> = WEAPONS.iter().collect();
        weapons.sort_by_key(|w| (w.dwarf, !l.save.owns(w)));
        let mut dwarf = None;
        let mut toggled = None;
        for (i, w) in weapons.into_iter().enumerate() {
            if dwarf.replace(w.dwarf).is_some_and(|d| d != w.dwarf) {
                ui.add_space(10.0);
            }
            let missing = l.missing(w);
            let new = find(&self.unlocked, w);
            let owned = l.save.owns(w);
            let enabled = self.can_unlock(l, w);
            stripe(ui, i, |ui| {
                // 整行都能点，也都能看到超频名单；开关画在它上面。
                let row = ui.interact(ui.max_rect(), ui.scope_id().with(&w.en), Sense::click());
                let mut on = missing.is_empty() || self.unlock.contains(&w.id);
                let toggle = ui.add_enabled_ui(enabled, |ui| toggle(ui, &mut on, &w.zh));
                if enabled && (toggle.inner.clicked() || row.clicked()) {
                    toggled = Some(w.id);
                }
                let mut color = dwarf_color(w.dwarf);
                if !owned && !enabled {
                    color = color.gamma_multiply(0.45);
                }
                ui.add(Label::new(RichText::new(&w.zh).color(color)).selectable(false));
                let total = w.overclocks.len();
                let have = total - missing.len();
                let (text, fill) = if !new.is_empty() {
                    (format!("新解锁 {}", new.len()), GREEN)
                } else if missing.is_empty() {
                    ("已全部解锁".to_owned(), GREEN)
                } else if !owned {
                    ("没拥有".to_owned(), GRAY)
                } else {
                    (format!("已有 {have}/{total}"), GRAY)
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    tag(ui, &text, 84.0, fill);
                    colored_tag(ui, w.dwarf.zh(), 58.0, GRAY, color);
                });
                let (title, ocs) = if new.is_empty() {
                    ("还没有的超频", missing)
                } else {
                    ("刚解锁的超频", new)
                };
                if !ocs.is_empty() {
                    row.on_hover_ui_at_pointer(|ui| {
                        ui.colored_label(DIM, title);
                        for oc in ocs {
                            ui.label(&oc.zh);
                        }
                    });
                }
            });
        }
        if let Some(id) = toggled {
            if !self.unlock.remove(&id) {
                self.unlock.insert(id);
            }
            self.status = None;
        }
    }

    fn backup_list(&mut self, ui: &mut egui::Ui) {
        if self.backups.is_empty() {
            ui.weak("还没有备份。每次修改和还原前也会自动备份。");
        }
        let mut confirmed = None;
        for (i, b) in self.backups.iter().enumerate() {
            stripe(ui, i, |ui| {
                let asking = match &self.confirm {
                    Some((action, dir)) if *dir == b.dir => Some(*action),
                    _ => None,
                };
                if let Some(action) = asking {
                    let (yes, warning) = match action {
                        Confirm::Restore => ("确定还原", "之后的进度会消失，但会先备份现在的。"),
                        Confirm::Delete => ("确定删除", "删除后无法恢复。"),
                    };
                    let ready = action == Confirm::Delete || !self.running;
                    let button = Button::new(RichText::new(yes).color(Color32::WHITE))
                        .fill(Color32::DARK_RED);
                    if ui.add_enabled(ready, button).clicked() {
                        confirmed = Some((action, b.clone()));
                    }
                    if ui.button("取消").clicked() {
                        self.confirm = None;
                    }
                    ui.label(time(b));
                    ui.colored_label(ui.visuals().warn_fg_color, warning);
                    return;
                }
                if ui.button("删除").clicked() {
                    self.confirm = Some((Confirm::Delete, b.dir.clone()));
                }
                if ui.add_enabled(!self.running, Button::new("还原")).clicked() {
                    self.confirm = Some((Confirm::Restore, b.dir.clone()));
                }
                ui.label(time(b));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    match b.kind {
                        Kind::Auto => tag(ui, "自动", 44.0, GRAY),
                        Kind::Manual => tag(ui, "手动", 44.0, GREEN),
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(RichText::new(&b.note).color(DIM)).truncate());
                    });
                });
            });
        }
        if let Some((action, b)) = confirmed {
            self.confirm = None;
            self.confirmed(action, &b);
        }
    }

    /// 底部：左边是状态，右边是按钮。
    fn bottom_line(&mut self, ui: &mut egui::Ui) {
        let pending = self.pending();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match self.page {
            Page::Edit => {
                let ready = pending.is_some() && !self.running;
                if ui.add_enabled(ready, Button::new("写入存档")).clicked() {
                    self.write();
                }
                self.status_text(ui, pending);
            }
            Page::Backups => {
                if ui.button("打开备份文件夹").clicked() {
                    let opened = std::fs::create_dir_all(&self.backup_root).and_then(|_| {
                        std::process::Command::new("explorer")
                            .arg(&self.backup_root)
                            .spawn()
                    });
                    if let Err(e) = opened {
                        self.status = Some(Err(format!("打不开备份文件夹：{e}")));
                    }
                }
                self.status_text(ui, None);
            }
        });
    }

    fn status_text(&self, ui: &mut egui::Ui, pending: Option<String>) {
        const RED: Color32 = Color32::LIGHT_RED;
        let (badge, color, text) = match (&self.loaded, &self.status) {
            (_, Some(Err(e))) => ("没有完成", RED, e.clone()),
            (None, _) => (
                "没有存档",
                RED,
                "请先运行一次游戏，或点右上角“选择文件”。".into(),
            ),
            (Some(Err(e)), _) => ("不能修改", RED, e.clone()),
            _ if self.running => (
                "游戏运行中",
                Color32::LIGHT_YELLOW,
                "完全退出游戏后才能写入和还原。".into(),
            ),
            (_, Some(Ok(text))) => ("完成", Color32::LIGHT_GREEN, text.clone()),
            _ => match pending {
                Some(text) => ("还没写入", Color32::LIGHT_YELLOW, text),
                None => return,
            },
        };
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.label(
                RichText::new(format!(" {badge} "))
                    .color(Color32::BLACK)
                    .background_color(color),
            );
            ui.add(Label::new(text).truncate());
        });
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        self.poll();
        ui.ctx().request_repaint_after(POLL);
        egui::Panel::bottom("bottom").show(ui, |ui| self.bottom_line(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            self.save_line(ui);
            ui.separator();
            self.tabs(ui);
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt(self.page as u8)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    match self.page {
                        Page::Edit => self.weapon_list(ui),
                        Page::Backups => self.backup_list(ui),
                    }
                });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn find<'a>(plan: &'a UnlockPlan, weapon: &Weapon) -> &'a [&'static Overclock] {
    plan.added
        .iter()
        .find(|(w, _)| w.id == weapon.id)
        .map_or(&[], |(_, ocs)| ocs)
}

/// 游戏里的职业代表色。
fn dwarf_color(dwarf: Dwarf) -> Color32 {
    match dwarf {
        Dwarf::Driller => Color32::from_rgb(235, 190, 70),
        Dwarf::Engineer => Color32::from_rgb(240, 105, 90),
        Dwarf::Gunner => Color32::from_rgb(125, 200, 100),
        Dwarf::Scout => Color32::from_rgb(95, 170, 245),
    }
}

/// 列表的一行，隔行换底色。
fn stripe(ui: &mut egui::Ui, index: usize, content: impl FnOnce(&mut egui::Ui)) {
    let fill = if index % 2 == 1 {
        ui.visuals().faint_bg_color
    } else {
        Color32::TRANSPARENT
    };
    egui::Frame::NONE.fill(fill).show(ui, |ui| {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), ROW),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_size(vec2(ui.available_width(), ROW));
                content(ui);
            },
        );
    });
}

fn tag(ui: &mut egui::Ui, text: &str, width: f32, fill: Color32) {
    let color = if fill == GREEN {
        Color32::BLACK
    } else {
        Color32::from_gray(150)
    };
    colored_tag(ui, text, width, fill, color);
}

fn colored_tag(ui: &mut egui::Ui, text: &str, width: f32, fill: Color32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
    ui.painter().rect_filled(rect, CORNER, fill);
    ui.put(
        rect,
        Label::new(RichText::new(text).size(14.0).color(color)).selectable(false),
    );
}

/// 圆头的开关。
fn toggle(ui: &mut egui::Ui, on: &mut bool, name: &str) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(36.0, 18.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, name)
    });
    let visuals = ui.style().interact_selectable(&response, *on);
    let slide = ui.ctx().animate_bool(response.id, *on);
    let radius = rect.height() / 2.0;
    let x = egui::lerp(rect.left() + radius..=rect.right() - radius, slide);
    ui.painter().rect_filled(rect, radius, visuals.bg_fill);
    ui.painter().circle(
        egui::pos2(x, rect.center().y),
        radius * 0.75,
        visuals.bg_fill,
        visuals.fg_stroke,
    );
    response
}

fn time(b: &Backup) -> String {
    b.created.format("%Y-%m-%d %H:%M:%S").to_string()
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// egui 自带的深色样式，圆角改小，只留一点点。
fn install_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        for font in style.text_styles.values_mut() {
            font.size = 16.0;
        }
        // 默认的 0.5 会把笔画加粗，笔画多的汉字会糊在一起。
        style.visuals.text_options.color_transfer_function =
            egui::epaint::FontColorTransferFunction::Gamma(0.75);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        let v = &mut style.visuals;
        v.menu_corner_radius = CORNER;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CORNER;
        }
    });
}

fn default_backup_root() -> PathBuf {
    documents()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("DRG_Save_Backups")
}

/// “文档”可能被用户挪过位置，所以从注册表读。
fn documents() -> Result<PathBuf> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders")?;
    let path: String = key.get_value("Personal").context("找不到“文档”文件夹")?;
    Ok(path.into())
}

/// egui 自带字体没有汉字，所以内置思源黑体的常用字，生僻字再找系统字体。
fn install_chinese_font(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, data: egui::FontData, first: bool| {
        fonts.font_data.insert(name.into(), data.into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let list = fonts.families.entry(family).or_default();
            list.insert(if first { 0 } else { list.len() }, name.into());
        }
    };
    let builtin = include_bytes!("../assets/NotoSansSC-Regular-subset.ttf");
    add("chinese", egui::FontData::from_static(builtin), true);
    let windows = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into()));
    if let Some(bytes) = ["msyh.ttc", "msyh.ttf", "simsun.ttc"]
        .iter()
        .find_map(|f| std::fs::read(windows.join("Fonts").join(f)).ok())
    {
        add("system", egui::FontData::from_owned(bytes), false);
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
#[path = "../tests/fixture/mod.rs"]
#[allow(dead_code)]
mod fixture;

#[cfg(test)]
mod tests {
    use std::fs;

    use egui_kittest::{Harness, kittest::Queryable};

    use super::fixture::Fixture;
    use super::*;

    struct Env {
        dir: tempfile::TempDir,
        original: Vec<u8>,
    }

    impl Env {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let original = Fixture::default().build();
            fs::write(dir.path().join("1_Player.sav"), &original).unwrap();
            Self { dir, original }
        }

        fn save(&self) -> Vec<u8> {
            fs::read(self.dir.path().join("1_Player.sav")).unwrap()
        }

        fn open(&self, game: fn() -> bool) -> Harness<'static, App> {
            let options = Options {
                save: Some(self.dir.path().join("1_Player.sav")),
                backups: Some(self.dir.path().join("backups")),
                test_unowned: false,
            };
            Harness::builder()
                .with_size(crate::WINDOW)
                .with_context_setup(|ctx| {
                    install_style(ctx);
                    install_chinese_font(ctx);
                })
                .build_ui_state(
                    |ui, app: &mut App| app.show(ui),
                    App::with_game_check(options, game),
                )
        }
    }

    /// 点一个按钮，按钮不存在时失败。
    fn click(ui: &mut Harness<'_, App>, label: &str) {
        ui.get_by_role_and_label(egui::accesskit::Role::Button, label)
            .click();
        ui.run_steps(3);
    }

    fn click_first(ui: &mut Harness<'_, App>, label: &str) {
        ui.get_all_by_role_and_label(egui::accesskit::Role::Button, label)
            .next()
            .unwrap()
            .click();
        ui.run_steps(3);
    }

    fn summary(bytes: &[u8]) -> (usize, u32) {
        let save = SaveFile::parse(bytes).unwrap();
        (save.plan_unlock(false).count(), save.cores().unwrap())
    }

    #[test]
    fn edit_then_restore_through_the_interface() {
        let env = Env::new();
        let mut ui = env.open(|| false);
        click(&mut ui, "写入存档");
        assert!(env.save() == env.original, "没有改动时不能写入");
        click(&mut ui, "全部解锁");
        assert!(ui.query_by_label("解锁 62 个超频").is_some());
        click(&mut ui, "全部取消");
        assert!(ui.state().pending().is_none());

        click(&mut ui, "全部解锁");
        ui.state_mut().cores = Some(25);
        ui.run_steps(1);
        assert!(
            ui.query_by_label("解锁 62 个超频，空白核心 0 → 25")
                .is_some()
        );
        assert!(env.save() == env.original, "写入前不能动存档");
        click(&mut ui, "写入存档");
        assert_eq!(summary(&env.save()), (0, 25));
        assert_eq!(ui.state().backups.len(), 1, "两项修改只备份一次");
        assert_eq!(ui.state().unlocked.count(), 62, "列表里显示刚解锁的内容");
        assert!(ui.state().pending().is_none());

        ui.get_by_label("备份与还原").click();
        ui.run_steps(3);
        click(&mut ui, "还原");
        click(&mut ui, "取消");
        assert_eq!(summary(&env.save()), (0, 25), "取消后不能还原");
        click(&mut ui, "还原");
        click(&mut ui, "确定还原");
        assert!(env.save() == env.original);
        assert_eq!(ui.state().backups.len(), 2);
        assert_eq!(ui.state().unlocked.count(), 0);
    }

    #[test]
    fn toggles_choose_single_weapons() {
        let env = Env::new();
        let mut ui = env.open(|| false);
        let owned = WEAPONS.iter().find(|w| w.starter).unwrap();
        let save = SaveFile::parse(&env.original).unwrap();
        let unowned = WEAPONS.iter().find(|w| !save.owns(w)).unwrap();
        for w in [owned, unowned] {
            ui.get_by_role_and_label(egui::accesskit::Role::CheckBox, &w.zh)
                .click();
            ui.run_steps(3);
        }
        click(&mut ui, "写入存档");
        let added = owned.overclocks.len();
        assert_eq!(summary(&env.save()), (62 - added, 0));
        let after = SaveFile::parse(&env.save()).unwrap();
        assert!(
            unowned
                .overclocks
                .iter()
                .all(|o| !after.known_schematics().contains(&o.id)),
            "没拥有的武器不能解锁"
        );
    }

    #[test]
    fn hovering_a_weapon_lists_its_overclocks() {
        let env = Env::new();
        let mut ui = env.open(|| false);
        let w = WEAPONS.iter().find(|w| w.starter).unwrap();
        assert!(ui.query_by_label(&w.overclocks[0].zh).is_none());
        ui.get_by_role_and_label(egui::accesskit::Role::Label, &w.zh)
            .hover();
        ui.run_steps(60);
        for oc in &w.overclocks {
            assert!(ui.query_by_label(&oc.zh).is_some(), "{}", oc.zh);
        }
        // 点武器名和点开关一样。
        ui.get_by_role_and_label(egui::accesskit::Role::Label, &w.zh)
            .click();
        ui.run_steps(3);
        assert!(ui.state().unlock.contains(&w.id));
    }

    #[test]
    fn typing_cores_then_writing_without_enter() {
        // 超过上限的数字会按上限写入。
        for (typed, written) in [("20", 20), ("5000", MAX_CORES)] {
            let env = Env::new();
            let mut ui = env.open(|| false);
            ui.get_by_role_and_label(egui::accesskit::Role::SpinButton, "空白核心")
                .click();
            ui.run_steps(3);
            ui.event(egui::Event::Text(typed.into()));
            ui.run_steps(3);
            click(&mut ui, "全部解锁");
            click(&mut ui, "写入存档");
            assert_eq!(summary(&env.save()), (0, written), "输入 {typed}");
        }
    }

    #[test]
    fn cores_only_does_not_unlock() {
        let env = Env::new();
        let mut ui = env.open(|| false);
        ui.state_mut().cores = Some(7);
        ui.run_steps(1);
        click(&mut ui, "写入存档");
        assert_eq!(summary(&env.save()), (62, 7));
    }

    #[test]
    fn only_backup_works_while_the_game_runs() {
        let env = Env::new();
        let mut ui = env.open(|| true);
        click(&mut ui, "全部解锁");
        click(&mut ui, "写入存档");
        assert!(env.save() == env.original);
        ui.get_by_label("备份与还原").click();
        ui.run_steps(3);
        click(&mut ui, "新建备份");
        click(&mut ui, "新建备份");
        assert_eq!(ui.state().backups.len(), 2);
        click_first(&mut ui, "还原");
        assert!(ui.state().confirm.is_none());

        click_first(&mut ui, "删除");
        assert_eq!(ui.state().backups.len(), 2, "删除要先确认");
        click(&mut ui, "确定删除");
        assert_eq!(ui.state().backups.len(), 1);
    }
}
