# 深岩银河存档工具

《Deep Rock Galactic》Steam 版的存档工具，Windows 单文件程序。

- **修改存档**：打开武器的开关，或点“全部解锁”，再改空白核心的数量（0–999），最后一次写入。解锁会把还没有的超频加进锻造台的待锻造列表，锻造仍然需要材料。只能解锁已拥有的武器，写入后列表里会标出每把武器新解锁了几个，鼠标停在武器上能看到具体名字。
- **备份与还原**：手动备份可以写备注；每次写入和还原前都会自动备份。备份在“文档\DRG_Save_Backups”，不会自动删除。

## 使用

1. 完全退出游戏。
2. 打开 `drg-save-editor.exe`，它会自动找到存档。
3. 修改后启动游戏。如果 Steam 提示云存档冲突，选择本地存档。

存档里还没有任何超频数据时不能解锁，需要先在游戏里获得一个超频。

## 安全措施

- 游戏正在运行，或者无法确认是否已退出时，拒绝修改和还原。
- 存档必须能逐字节原样还原才允许修改，所以游戏更新了格式时会拒绝，而不是写坏。
- 新存档先写到临时文件，核对后再替换。

## 开发

```
cargo test
cargo build --release    # target/release/drg-save-editor.exe
```

- 发布时在构建命令后加上 `--config "target.'cfg(windows)'.rustflags=['--remap-path-prefix=<用户目录>\.cargo=cargo']"`，否则 exe 里会带有本机用户名。
- 用真实存档测试（只读）：设置环境变量 `DRG_TEST_SAVES=<存档目录>` 再运行 `cargo test`。
- `--save <文件>`、`--backups <目录>`：打开指定的存档和备份目录，适合拿副本测试。
- `--test-unowned`：允许解锁没拥有的武器。大批量添加还没在游戏里测过，所以平时不能打开这些武器的开关。

### 游戏更新后重新生成清单

`data/catalog.json` 来自游戏文件。需要 [repak](https://github.com/trumank/repak) 和 [UAssetGUI](https://github.com/atenfyr/UAssetGUI)：

1. 用 repak 从 `FSD-WindowsNoEditor.pak` 解包 `FSD/Content/WeaponsNTools`、`FSD/Content/Character/InventoryLists` 和 `FSD/Content/Localization/Game`。
2. 用 `UAssetGUI tojson <uasset> <json> VER_UE4_27` 把 `OSB_*`、`OC_*`、`ID_*`、`IDAT_*` 导出到同一个目录；`BP_<职业>Inventory` 导出为 `INV_<职业>.json`。
3. 运行 `python tools/build_catalog.py <json 目录> <解包目录>`，并更新测试里的数量。

### 界面字体

`assets/NotoSansSC-Regular-subset.ttf` 是思源黑体（Noto Sans SC）的常用字子集，由 `tools/build_font.py` 生成，按 [SIL Open Font License](assets/OFL.txt) 使用。

## 许可证

[MIT](LICENSE)。内置字体除外，它使用 [SIL Open Font License](assets/OFL.txt)。
