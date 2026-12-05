# WindInput_ConfigTool

清风输入法（WindInput）的 `config.toml` 配置修改辅助工具。

Windows x64 便携式 TOML 配置对比编辑器：左侧只读展示默认配置，右侧编辑用户覆盖配置，保存时自动备份。单文件程序，不安装、不写注册表、不联网。

- 当前版本：**v0.4.0**
- 界面：windui 0.39.1 自绘，无 Electron / WebView
- 构建：Rust `x86_64-pc-windows-gnu`，静态链接

## 功能

### 三列对比

- **配置结构**：按点分层展示段名（如 `schema > codetable > frequency`），支持折叠，顶部固定当前段。
- **默认配置**：`data\config.toml` 全量内容与注释，只读；被用户覆盖的条目带标记：
  - `[覆]`：用户配置中存在该键，值与默认相同
  - `[覆][改]`：用户配置中存在该键，值与默认不同
- **用户配置**：`userdata\config.toml` 完整 TOML（含注释、段头、空行），可编辑。

### 编辑与保存

- 左列点键行，点右侧「修改」把该键加入用户配置，不携带默认注释。
- 右列值默认显示为普通文字，左键点击进入输入框编辑；右击条目可删除。
- 保存写回用户 `config.toml`，保留段分组与注释，并在程序目录生成备份：

```text
Backup\config_Back_YYYYMMDD_HHMMSS.toml
```

### 定位与搜索

- 两列各自带搜索框，「上一项 / 下一项」跳转并高亮匹配项。
- 匹配键名、值、注释、键路径，不区分大小写。
- 左右列双向定位；树形栏同步选中，目标在折叠段内会自动展开。

### 显示与操作

- 语法配色：注释绿色、键名蓝色、值橙色、段头紫色。
- 长注释按列宽折行；跨行数组、内联表、三引号字符串折叠成一行显示与保存。
- 三列分隔条可拖动调整宽度，仅本次会话有效。
- 默认深色主题，标题栏右上角可切换浅色/深色，仅本次会话有效。
- 标题栏同排显示加载统计：`已加载默认配置（N 条），用户覆盖 M 条`。

### 键盘

| 按键 | 作用 |
| --- | --- |
| `PageUp` / `PageDown` | 当前列向上/向下翻 10 行，按实际渲染行高计算 |
| `Up` / `Down` | 当前列向上/向下移动 1 行 |
| `Esc` | 在右列编辑框中退出编辑，放弃本次输入；不关闭窗口 |

“当前列”指最近点击过行的那一列，默认是用户配置列。

### 其它

- **重新加载**：默认配置路径行最右侧，放弃未保存修改并重新读取两份配置。
- **重启输入法服务**：调用所选程序的 `wind_input restart`，后台执行，不弹控制台窗口。
- **命令行路径**：`WindInput_ConfigTool.exe "X:\Program\WindInput\wind_input.exe"`，也支持把 `wind_input.exe` 拖到程序图标上。
- 完全便携：不生成配置文件、不写注册表、不联网。

## 下载与使用

到 [Releases](https://github.com/100730088/WindInput_ConfigTool/releases) 下载：

| 资产 | 说明 |
| --- | --- |
| `WindInput_ConfigTool.exe` | 单文件程序，直接运行 |
| `WindInput_ConfigTool-0.4.0-portable.zip` | 便携包，含 `README.txt`，解压即用 |
| `TomlSidecar-v03-src-0.4.0.zip` | 自包含源码包，含全部 crates.io 依赖，可离线构建 |

使用步骤：

1. 运行 `WindInput_ConfigTool.exe`。
2. 点顶部 `wind_input.exe路径` 行右侧的 `…`，选择 WindInput 的 `wind_input.exe`。
3. 程序自动派生：

```text
默认：<wind_input.exe 目录>\data\config.toml
用户：<wind_input.exe 目录>\userdata\config.toml
```

4. 左列找到要覆盖的键，点「修改」加入右列，修改值后点用户路径行最右侧的「保存」。

也可以带路径参数启动：

```bat
WindInput_ConfigTool.exe "X:\Program\WindInput\wind_input.exe"
```

## 从源码构建

### 前置条件

- Windows 10 / 11 x64
- Rust 1.85+，已安装 `x86_64-pc-windows-gnu` 目标
- MinGW-w64 `gcc.exe`（WinLibs 或 MSYS2）
- Python 3.8+（仅一键打包脚本需要）

### 一键构建

在仓库根目录执行：

```bat
python build-portable.py
```

首次构建会从 crates.io 下载依赖；如果目录中存在 `vendor-crates\`，脚本会自动改用 `--offline` 离线构建。产物：

```text
target\x86_64-pc-windows-gnu\release\WindInput_ConfigTool.exe
dist\WindInput_ConfigTool-0.4.0-portable.zip
```

### 手动构建

```bat
rustup target add x86_64-pc-windows-gnu
set RUSTFLAGS=-C target-feature=+crt-static -C linker=D:\mingw64\bin\gcc.exe -L native=%CD%\stubs
cargo build --release --locked --target x86_64-pc-windows-gnu
```

详细步骤与常见问题见 [BUILD.md](BUILD.md)。

## 目录结构

```text
WindInput_ConfigTool\
├─ src\
│  ├─ main.rs        界面、交互、搜索、树形栏、标题栏、命令行参数
│  └─ model.rs       TOML 行级解析、覆盖标记、序列化、路径派生
├─ vendor\           补丁版 windows-sys / windows-link
├─ stubs\            GNU 链接导入库
├─ sample\WindInput\ 示例默认配置 / 用户配置
├─ Cargo.toml / Cargo.lock
├─ build-portable.py 一键构建打包脚本
├─ README.md         本文件
├─ README.txt        面向使用者的纯文本说明（随便携包分发）
└─ BUILD.md          构建说明
```

`vendor\` 与 `stubs\` 是 GNU 目标构建的必要文件，不能删除。

## 技术说明

- **解析**：行级 TOML 解析，保留原始行、注释、空行与段头顺序；目标是“读进来什么样，保存回去还什么样”。
- **定位**：按每行实际渲染高度累加计算滚动偏移，折行注释与折叠值都能准确定位。
- **覆盖判断**：按键路径比较默认值与用户值，区分“存在且相同”与“存在且不同”。
- **序列化**：按段分组写回，避免重复段头，保留用户注释与空行。
- **便携**：主题、列宽、窗口尺寸只存在于当前会话。

## 已知行为

- `Esc` 不关闭窗口，退出请用标题栏「×」或 `Alt+F4`。
- 主题与列宽调整不持久化，重启恢复默认深色。
- 备份写在**程序所在目录**的 `Backup\` 下，不是配置文件目录。

## 许可证

仓库暂未附带开源许可证文件。如需使用、分发或修改，请先联系仓库作者。
