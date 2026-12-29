#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use std::path::PathBuf;

use eframe::egui;

const WINDOW: [f32; 2] = [640.0, 620.0];

/// 命令行选项，平时不需要，测试时用。
#[derive(Default)]
pub struct Options {
    /// 直接打开这份存档。
    save: Option<PathBuf>,
    /// 备份目录，默认在“文档”里。
    backups: Option<PathBuf>,
    /// 开放还没实测完的“包括没拥有的武器”。
    test_unowned: bool,
}

fn main() -> eframe::Result {
    let mut options = Options::default();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--save") => options.save = args.next().map(Into::into),
            Some("--backups") => options.backups = args.next().map(Into::into),
            Some("--test-unowned") => options.test_unowned = true,
            _ => {}
        }
    }
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(WINDOW)
            .with_min_inner_size([600.0, 300.0]),
        ..Default::default()
    };
    eframe::run_native(
        "深岩银河存档工具",
        native,
        Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, options)))),
    )
}
