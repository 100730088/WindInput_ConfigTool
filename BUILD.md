# 从源码构建 WindInput_ConfigTool 0.4

## 一、前置条件

- Windows 10 / 11 x64
- Rust 1.85 以上（建议 1.100），并已安装 `x86_64-pc-windows-gnu` 目标
- MinGW-w64 的 `gcc.exe`（WinLibs 或 MSYS2 均可），`gcc` 在 PATH 中
- Python 3.8 以上（仅 `build-portable.py` 打包脚本需要；直接 `cargo build` 不需要）

安装 GNU 目标：

```bat
rustup target add x86_64-pc-windows-gnu
```

验证：

```bat
rustup target list --installed
gcc --version
```

应能看到 `x86_64-pc-windows-gnu`，且 `gcc` 能正常输出版本号。

## 二、一键构建

在仓库根目录打开命令提示符，执行：

```bat
python build-portable.py
```

脚本会：

1. 查找工具链：环境变量 `WINDI_TOOLCHAIN` > 同级 `_toolchain\` > 系统 PATH 中的 `cargo` / `gcc`；
2. 用 `--locked --target x86_64-pc-windows-gnu` 编译；
3. 把产物打包到上一级的 `dist\WindInput_ConfigTool-0.4.0-portable.zip`。

首次构建会从 crates.io 下载依赖。若仓库目录中存在 `vendor-crates\`（自包含源码包内附带），脚本会自动追加 `--offline`，改为完全离线构建。

产物位置：

```text
target\x86_64-pc-windows-gnu\release\WindInput_ConfigTool.exe
dist\WindInput_ConfigTool-0.4.0-portable.zip
```

## 三、离线构建

从 Releases 下载 `TomlSidecar-v03-src-0.4.0.zip`，解压后目录内已经包含：

| 路径 | 作用 |
| --- | --- |
| `vendor-crates\` | 全部 crates.io 依赖源码（含 windui 0.39.1） |
| `.cargo\config.toml` | 把 crates.io 源码替换到 `vendor-crates` |
| `vendor\windows-link\` | 补丁版：把 `raw-dylib` 改成普通 `dylib` |
| `vendor\windows-sys\` | 补丁版：同上，解决 GNU 链接问题 |
| `stubs\` | GNU 链接所需的 `.a` 导入库 |
| `Cargo.lock` | 依赖版本锁定 |

在该目录内执行 `python build-portable.py` 即可，全程不访问网络。

## 四、手动构建

```bat
set RUSTFLAGS=-C target-feature=+crt-static -C linker=D:\mingw64\bin\gcc.exe -L native=%CD%\stubs
cargo build --release --locked --target x86_64-pc-windows-gnu
```

产物：

```text
target\x86_64-pc-windows-gnu\release\WindInput_ConfigTool.exe
```

说明：

- `RUSTFLAGS` 必须带 `+crt-static`，否则 exe 会依赖 MinGW 运行库；
- `-L native=...\stubs` 指向仓库内的 `stubs` 目录，路径按实际位置替换；
- release profile 已设置 `windows_subsystem = "windows"`，不会弹出控制台窗口。

## 五、常见问题

- **`no matching package named 'windui' found`**  
  当前目录不对，请在仓库根目录执行；离线构建还需确认 `.cargo\config.toml` 与 `vendor-crates\` 存在。

- **链接报 `api-ms-win-*` 未定义**  
  `stubs\` 不完整，或 `RUSTFLAGS` 里的 `-L native=...\stubs` 路径不对。

- **启动时弹出黑色控制台窗口**  
  请使用 `--release`；debug 构建会保留控制台。

- **找不到 cargo / gcc**  
  确认 PATH 后重新打开终端；或把 `cargo.exe` / `gcc.exe` 所在目录加入 PATH。

## 六、目录结构

```text
WindInput_ConfigTool\
├─ src\                  主源码（main.rs / model.rs）
├─ vendor\               补丁版 windows-sys / windows-link
├─ stubs\                GNU 链接导入库
├─ sample\WindInput\     示例默认配置 / 用户配置
├─ Cargo.toml / Cargo.lock
├─ build-portable.py      一键构建打包脚本
├─ README.md              项目说明
├─ README.txt             程序使用说明
└─ BUILD.md               本文件
```
