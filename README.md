# WindInput 用户配置工具

一个 Windows x64 便携式 TOML 配置对比编辑器，用于管理 WindInput 输入法的默认配置与用户覆盖配置。

程序为单文件 `WindInput_ConfigTool.exe`，解压即用：不安装、不写注册表、不生成配置文件、不联网。

- 当前版本：**v0.5.0**
- 源码仓库：<https://github.com/100730088/WindInput_ConfigTool>
- 发布下载：<https://github.com/100730088/WindInput_ConfigTool/releases>
- 界面库：[windui 0.39.1](https://github.com/huanfeng/wind-ui-rust)（自绘，无 Electron / WebView）
- 构建目标：`x86_64-pc-windows-gnu`，静态链接，release 约 1 MB

---

## 它解决什么问题

WindInput 有两份配置：

| 配置 | 位置 | 特点 |
| --- | --- | --- |
| 默认配置 | `<wind_input.exe 所在目录>\data\config.toml` | 全量键值，带完整注释，只读 |
| 用户配置 | `<wind_input.exe 所在目录>\userdata\config.toml` | 只包含需要覆盖的键 |

手工编辑用户配置时，容易漏看默认值、写错段名，或覆盖了不该覆盖的项。本工具把两份配置并排展示，左侧作为只读参照，右侧只维护差异项，保存时自动备份。

---

## 主要功能

### 三列对比

- **配置结构**：按点分层展示段名，如 `schema > codetable > frequency`；支持折叠/展开，顶部固定显示当前段。
- **默认配置**：完整 TOML 与注释，只读；已被用户覆盖的条目带标记：
  - `[覆]`：用户配置中存在该键，值与默认相同
  - `[覆][改]`：用户配置中存在该键，值与默认不同
- **用户配置**：完整 TOML（含注释、段头、空行），可编辑。

### 编辑与保存

- 左列点键行 → 右侧出现「修改」→ 只把键值复制进用户配置，不携带默认注释。
- 右列值默认是普通文字，左键点击才进入输入框编辑；右击条目可删除。
- 保存写回用户 `config.toml`，保留段分组与注释，并在程序目录生成备份：

```text
Backup\config_Back_YYYYMMDD_HHMMSS.toml
```

### 定位与搜索

- 左右两列各自带搜索框，「上一项 / 下一项」跳转并高亮匹配项。
- 匹配键名、值、注释、键路径，不区分大小写；搜索不会过滤列表。
- 左列选中条目，右列自动定位；右列选中条目，左列也定位；树形栏同步选中，折叠段会自动展开。

### 显示细节

- 语法配色：注释绿色、键名蓝色、值橙色、段头紫色。
- 长注释按列宽折行；跨行数组、内联表、三引号字符串折叠成一行显示与保存。
- 三列之间的分隔条可拖动调整宽度，仅本次会话有效。
- 默认深色主题；标题栏右上角可切换浅色/深色，仅本次会话有效。

### 键盘

| 按键 | 作用 |
| --- | --- |
| `PageUp` / `PageDown` | 当前列向上/向下翻 10 行（按实际渲染行高计算） |
| `Up` / `Down` | 当前列向上/向下移动 1 行 |
| `Esc` | 在右列编辑框中退出编辑，放弃本次输入；不关闭窗口 |

“当前列”指最近点击过行的那一列；默认作用于用户配置列。焦点在搜索框时同样有效。

### 其它

- **重新加载**：位于默认配置路径行最右侧，放弃未保存修改并重新读取两份配置。
- **重启输入法服务**：位于 `wind_input.exe路径` 行最右侧，后台调用 `wind_input restart`，不弹控制台窗口，结果显示在底部状态栏。
- **命令行路径**：支持启动时直接传入 `wind_input.exe` 路径，也支持把程序文件拖到本程序图标上。
- **无参数自动定位**：双击启动时会先枚举进程，找到正在运行的 `wind_input.exe` 的完整路径并直接加载；找不到才留空。优先级为：命令行参数 > 运行中的进程 > 手动选择。

---

## 快速开始

### 方式一：直接使用便携包

1. 解压 `dist\WindInput_ConfigTool-0.5.0-portable.zip` 到任意目录。
2. 双击 `WindInput_ConfigTool.exe`。若 WindInput 正在运行，程序会自己找到
   `wind_input.exe` 的位置并直接加载配置，状态栏提示“已自动定位到运行中的
   wind_input.exe”；没找到时再点顶部 `wind_input.exe路径` 行右侧的 `…` 手动选择。
3. 程序自动派生两份配置路径：

```text
默认：<wind_input.exe 目录>\data\config.toml
用户：<wind_input.exe 目录>\userdata\config.toml
```

4. 在左列找到要覆盖的键，点「修改」加入右列，编辑值后点用户路径行最右侧的「保存」。

### 方式二：带路径启动

```bat
WindInput_ConfigTool.exe "X:\Program\WindInput\wind_input.exe"
```

路径含空格时必须加英文双引号。启动后标题栏显示加载统计，例如：

```text
已加载默认配置（479 条），用户覆盖 219 条
```

### 方式三：从启动器或自定义命令启动

如果使用支持自定义命令的启动器，可以把程序注册成一个条目，启动时直接把 `wind_input.exe` 路径作为参数传入：

```text
$CC("ConfigTool", proc.run("${USER_DATA}\Tools\WindInput_ConfigTool.exe", "X:\Program\WindInput\wind_input.exe"))
```

说明：

- `$CC("ConfigTool", …)` 表示新增一个名为 `ConfigTool` 的自定义命令条目。
- `proc.run(程序路径, 参数)` 的第一个参数是本工具的 `WindInput_ConfigTool.exe` 路径，第二个参数是传给它的 `wind_input.exe` 路径。
- `${USER_DATA}` 是启动器的用户数据目录变量，按实际安装位置替换；也可以直接写绝对路径，例如 `D:\Tools\WindInput_ConfigTool.exe`。
- 上面这行等价于在命令行执行：

```bat
"<USER_DATA>\Tools\WindInput_ConfigTool.exe" "X:\Program\WindInput\wind_input.exe"
```

启动后会自动应用该路径，并派生默认配置与用户配置位置；路径变化时只需修改第二个参数。

### 试用示例

`TomlSidecar-v03\sample\WindInput\` 下有一套最小示例（`wind_input.exe` 为占位文件）：

```text
sample\WindInput\data\config.toml       默认配置（全量、带注释）
sample\WindInput\userdata\config.toml   用户配置（3 条覆盖）
```

选择示例中的 `wind_input.exe`，即可体验修改、保存与备份流程。

---

## 目录结构

```text
D:\WorkBuddy\2026-12-01-10-55-23\
├─ README.md                    本文件
├─ TomlSidecar-设计方案.md       设计与版本演进记录
├─ TomlSidecar-v03\             源码工程
│  ├─ src\
│  │  ├─ main.rs                界面、交互、搜索、树形栏、标题栏、命令行参数
│  │  └─ model.rs               TOML 行级解析、覆盖标记、序列化、路径派生
│  ├─ vendor-crates\            全部 crates.io 依赖源码（离线构建）
│  ├─ vendor\                   补丁版 windows-sys / windows-link
│  ├─ stubs\                    GNU 链接导入库
│  ├─ .cargo\config.toml        离线源码替换配置
│  ├─ Cargo.toml / Cargo.lock
│  ├─ build-portable.py         一键构建打包脚本
│  ├─ README.txt                程序内使用说明（随包分发）
│  ├─ BUILD.md                  构建说明
│  └─ sample\WindInput\         示例配置
├─ _toolchain\                  本项目独有：cargo 与依赖缓存
└─ dist\                        交付物
   ├─ WindInput_ConfigTool-0.5.0-portable.zip
   ├─ WindInput_ConfigTool-0.5.0-portable\   解压后的程序目录
   └─ TomlSidecar-v03-src-0.5.0.zip          自包含源码包
```

> `vendor-crates\`、`vendor\`、`stubs\`、`Cargo.lock` 是离线构建的必要文件，不能删除。

---

## 从源码构建

### 前置条件

- Windows 10 / 11 x64
- Rust 1.85+，已安装 `x86_64-pc-windows-gnu` 目标
- MinGW-w64 `gcc.exe`（WinLibs 或 MSYS2）
- Python 3.8+（仅打包脚本需要）

### 一键构建

在 `TomlSidecar-v03\` 目录内执行：

```bat
python build-portable.py
```

脚本会按组件查找工具链：

1. 环境变量 `WINDI_TOOLCHAIN` 指定的目录；
2. `cargo` 优先用同级的 `_toolchain\cargo\`（本项目依赖缓存）；
3. `rustup`、`mingw` 优先用共享目录 `D:\WorkBuddy\toolchains\`；
4. 都不完整时回退系统 `cargo` / `gcc`。

构建固定使用 `--locked --offline --target x86_64-pc-windows-gnu`，不会访问网络。产物：

```text
target\x86_64-pc-windows-gnu\release\WindInput_ConfigTool.exe
dist\WindInput_ConfigTool-0.5.0-portable.zip
```

### 手动构建

```bat
set RUSTFLAGS=-C target-feature=+crt-static -C linker=D:\mingw64\bin\gcc.exe -L native=D:\src\TomlSidecar-v03\stubs
cargo build --release --locked --offline --target x86_64-pc-windows-gnu
```

必须在源码目录内执行，否则 `.cargo\config.toml` 的离线替换不会生效。更多细节见 `TomlSidecar-v03\BUILD.md`。

---

## 交付物

| 文件 | 大小 | 说明 |
| --- | --- | --- |
| `dist\WindInput_ConfigTool-0.5.0-portable.zip` | 约 1.0 MB | 便携程序包，解压即用 |
| `dist\TomlSidecar-v03-src-0.5.0.zip` | 约 55 MB | 自包含源码包，含全部依赖，可离线编译 |

---

## 技术要点

- **UI**：windui 0.39.1 自绘界面，单个原生窗口，无 WebView。
- **解析**：行级 TOML 解析，保留原始行、注释、空行与段头顺序；不追求完整 TOML 语义，而是保证“读进来什么样，保存回去还什么样”。
- **定位**：按每行实际渲染高度累加计算滚动偏移，折行注释、折叠值都能准确定位。
- **覆盖判断**：按键路径比较默认值与用户值，区分“存在且相同”与“存在且不同”。
- **序列化**：按段分组写回，避免重复段头；保留用户注释与空行。
- **便携**：不读写任何外部配置；主题、列宽、窗口尺寸均只存在于当前会话。

---

## 已知行为

- `Esc` 不关闭窗口；退出请用标题栏「×」或 `Alt+F4`。
- 主题与列宽调整不持久化，重启恢复默认（深色）。
- 保存仅在点击「保存」时发生；「重新加载」会丢弃未保存修改。
- 备份文件写在**程序所在目录**的 `Backup\` 下，不是配置文件目录。

---

## 相关文档

- `TomlSidecar-v03\README.txt`：面向使用者的纯文本说明（随便携包分发）
- `TomlSidecar-v03\BUILD.md`：完整构建步骤与常见问题
- `TomlSidecar-设计方案.md`：设计原则、数据模型与各版本交互演进

---

本项目为内部工具，仓库内未附带开源许可证文件。
