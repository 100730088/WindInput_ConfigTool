# 从源码构建 WindInput用户配置工具 0.5

本源码包已包含全部 crates.io 依赖，**构建过程完全离线**，不需要联网下载 crate。

## 一、前置条件

- Windows 10 / 11 x64
- Rust 1.85 以上（建议 1.100），并已安装 `x86_64-pc-windows-gnu` 目标
- MinGW-w64 的 `gcc.exe`（WinLibs 或 MSYS2 均可），`gcc` 在 PATH 中
- Python 3.8 以上（仅 `build-portable.py` 打包脚本需要；直接 `cargo build` 不需要）

## 二、一键构建

1. 把整个源码包解压到任意目录，例如：

   ```
   D:\src\TomlSidecar-v03\
   ```

2. 在该目录打开命令提示符（cmd），执行：

   ```
   python build-portable.py
   ```

3. 脚本会**按组件分别**检测工具链，允许各组件分散在不同目录：
   - 环境变量 `WINDI_TOOLCHAIN` 指向的目录优先级最高；
   - `cargo`（含本项目依赖缓存）在源码目录同级的 `_toolchain\cargo\`，任务独有；
   - `rustup`、`mingw` 在共享目录 `D:\WorkBuddy\toolchains\`，供多个任务复用；
   - 若上述目录都不完整，则使用系统 PATH 中的 `cargo` 和 `gcc`，并在常见安装位置查找 MinGW。

4. 产物在源码目录的上一级：

   ```
   dist\WindInput_ConfigTool-0.5.0-portable.zip
   ```

## 三、准备工具链

### Rust GNU 目标

如果装的是默认 MSVC 工具链，只需补装 GNU 目标：

```
rustup target add x86_64-pc-windows-gnu
```

验证：

```
rustup target list --installed
```

应能看到 `x86_64-pc-windows-gnu`。

### MinGW-w64

任选其一：

- **WinLibs**：下载 x86_64 UCRT 版本，把其中的 `mingw64\bin` 加入 PATH。
- **MSYS2**：执行 `pacman -S mingw-w64-x86_64-gcc`，把 `C:\msys64\mingw64\bin` 加入 PATH。

验证：

```
gcc --version
```

改完 PATH 后请重新打开命令提示符。

## 四、完全离线说明

- 所有 crates.io 依赖已经导出到 `vendor-crates\`。
- 项目自带 `.cargo\config.toml`，把 crates.io 源码替换到该目录。
- 构建脚本固定使用 `--locked --offline`，不会访问网络。

**以下目录 / 文件不能删：**

| 路径 | 作用 |
| --- | --- |
| `vendor-crates\` | 全部 crates.io 依赖源码（含 windui 0.39.1） |
| `vendor\windows-link\` | 补丁版：把 `raw-dylib` 改成普通 `dylib` |
| `vendor\windows-sys\` | 补丁版：同上，解决 GNU 链接问题 |
| `stubs\` | GNU 链接所需的 `.a` 导入库 |
| `Cargo.lock` | 依赖版本锁定 |

## 五、手动构建（不用打包脚本）

在源码目录执行（把路径换成实际位置）：

```
set RUSTFLAGS=-C target-feature=+crt-static -C linker=D:\mingw64\bin\gcc.exe -L native=D:\src\TomlSidecar-v03\stubs
cargo build --release --locked --offline --target x86_64-pc-windows-gnu
```

产物：

```
target\x86_64-pc-windows-gnu\release\WindInput_ConfigTool.exe
```

注意：必须在源码目录内执行，否则 `.cargo\config.toml` 不会生效。

## 六、常见问题

- **`no matching package named 'windui' found`**  
  当前目录不对。请在 `TomlSidecar-v03` 目录内运行命令。

- **链接报 `api-ms-win-*` 未定义**  
  `stubs\` 不完整，或 `RUSTFLAGS` 里的 `-L native=...\stubs` 路径不对。

- **启动时弹出黑色控制台窗口**  
  请使用 `--release`；release profile 已设置 `windows_subsystem = "windows"`。

- **找不到 cargo / gcc**  
  确认 PATH 后重新打开终端；或把 `cargo.exe` / `gcc.exe` 所在目录加入 PATH。

## 七、目录结构

```
TomlSidecar-v03\
├─ src\                  主源码（main.rs / model.rs）
├─ vendor-crates\        全部第三方依赖源码（离线构建用）
├─ vendor\               补丁版 windows-sys / windows-link + stub-libs
├─ stubs\                GNU 链接导入库
├─ .cargo\config.toml     离线源码替换配置
├─ Cargo.toml / Cargo.lock
├─ build-portable.py      一键构建打包脚本
├─ README.txt             程序使用说明
├─ BUILD.md               本文件
└─ sample\WindInput\      示例默认配置 / 用户配置
```
