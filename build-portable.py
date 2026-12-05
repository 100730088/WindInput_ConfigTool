#!/usr/bin/env python3
"""Build and package WindInput_ConfigTool 0.4 as a portable Windows ZIP."""
import glob
import os
import pathlib
import shutil
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent
WORKSPACE = ROOT.parent
TARGET = "x86_64-pc-windows-gnu"
STUBS = ROOT / "stubs"
BUNDLED = WORKSPACE / "_toolchain"
# 项目独有：_toolchain\cargo（含本项目依赖缓存）；
# 共享工具链：D:\WorkBuddy\toolchains\（rustup / mingw），与 rust、w64devkit 并列复用。
SHARED = pathlib.Path(r"D:\WorkBuddy\toolchains")


def toolchain_bases():
    """候选工具链目录：环境变量 WINDI_TOOLCHAIN > 同级 _toolchain > 共享目录。"""
    bases = []
    override = os.environ.get("WINDI_TOOLCHAIN")
    if override:
        bases.append(pathlib.Path(override))
    bases += [BUNDLED, SHARED]
    return bases


def bundled_toolchain():
    """按组件查找工具链：cargo 缓存在项目 _toolchain，编译器在共享目录。"""
    bases = toolchain_bases()
    cargo_home = next(
        (b / "cargo" for b in bases if (b / "cargo" / "bin" / "cargo.exe").is_file()),
        None,
    )
    rustup_home = next(
        (b / "rustup" for b in bases if (b / "rustup" / "settings.toml").is_file()),
        None,
    )
    mingw_bin = next(
        (b / "mingw" / "mingw64" / "bin" for b in bases
         if (b / "mingw" / "mingw64" / "bin" / "gcc.exe").is_file()),
        None,
    )
    if cargo_home is None or mingw_bin is None:
        return None
    cargo = cargo_home / "bin" / "cargo.exe"
    gcc = mingw_bin / "gcc.exe"
    parts = []
    if cargo_home.parent == BUNDLED:
        parts.append("project _toolchain/cargo")
    else:
        parts.append(f"cargo ({cargo_home.parent})")
    if rustup_home is not None:
        parts.append(f"rustup ({rustup_home.parent})")
    parts.append(f"mingw ({mingw_bin.parents[1]})")
    return cargo, rustup_home, cargo_home, mingw_bin, gcc, " + ".join(parts)


def find_cargo():
    found = shutil.which("cargo")
    if found:
        return pathlib.Path(found)
    candidate = pathlib.Path.home() / ".cargo" / "bin" / "cargo.exe"
    return candidate if candidate.is_file() else None


def find_gcc():
    found = shutil.which("gcc")
    if found:
        return pathlib.Path(found)
    candidates = []
    for base in (os.environ.get("ProgramFiles"), os.environ.get("ProgramFiles(x86)")):
        if not base:
            continue
        candidates += glob.glob(os.path.join(base, "mingw-w64", "*", "mingw64", "bin", "gcc.exe"))
        candidates += glob.glob(os.path.join(base, "msys64", "mingw64", "bin", "gcc.exe"))
    candidates += [
        r"C:\mingw64\bin\gcc.exe",
        r"C:\msys64\mingw64\bin\gcc.exe",
        r"D:\mingw64\bin\gcc.exe",
    ]
    for candidate in candidates:
        if pathlib.Path(candidate).is_file():
            return pathlib.Path(candidate)
    return None


def main():
    env = os.environ.copy()
    bundled = bundled_toolchain()
    if bundled:
        cargo, rustup_home, cargo_home, mingw_bin, gcc, base = bundled
        env["CARGO_HOME"] = str(cargo_home)
        if rustup_home is not None:
            env["RUSTUP_HOME"] = str(rustup_home)
        env["PATH"] = str(mingw_bin) + os.pathsep + env.get("PATH", "")
        source = f"mixed toolchain ({base})"
    else:
        cargo = find_cargo()
        gcc = find_gcc()
        if cargo is None:
            sys.exit("找不到 cargo：请先安装 Rust 并把 cargo 加入 PATH，或安装 rustup。")
        if gcc is None:
            sys.exit("找不到 gcc：请安装 MinGW-w64，并把 mingw64\\bin 加入 PATH。")
        env["PATH"] = (
            str(cargo.parent) + os.pathsep + str(gcc.parent) + os.pathsep + env.get("PATH", "")
        )
        source = "system toolchain"

    gcc_fwd = str(gcc).replace("\\", "/")
    stubs_fwd = str(STUBS).replace("\\", "/")
    env["RUSTFLAGS"] = (
        "-C target-feature=+crt-static "
        f"-C linker={gcc_fwd} -L native={stubs_fwd}"
    )
    print(f"toolchain: {source}")
    print(f"cargo: {cargo}")
    print(f"gcc:   {gcc}")
    offline = (ROOT / "vendor-crates").is_dir()
    print("target: " + TARGET + (" (offline, vendored sources)" if offline else " (crates.io)"))

    args = [str(cargo), "build", "--release", "--locked"]
    if offline:
        args.append("--offline")
    args += [
        "--target", TARGET,
        "--manifest-path", str(ROOT / "Cargo.toml"),
    ]
    subprocess.run(args, env=env, cwd=ROOT, check=True)

    exe = ROOT / "target" / TARGET / "release" / "WindInput_ConfigTool.exe"
    package_name = "WindInput_ConfigTool-0.4.0-portable"
    stage = WORKSPACE / "dist" / package_name
    stage.mkdir(parents=True, exist_ok=True)

    shutil.copy2(exe, stage / "WindInput_ConfigTool.exe")
    shutil.copy2(ROOT / "README.txt", stage / "README.txt")

    # 本版完全不保存配置：清掉历史版本遗留的便携配置文件。
    for stale in (
        "TomlSidecar.toml",
        "WindInput用户配置工具.toml",
        "WindInput_ConfigTool.toml",
        "selftest.log",
    ):
        (stage / stale).unlink(missing_ok=True)

    # 复制示例 WindInput 目录（占位 exe + 默认配置 + 用户配置）。
    sample_src = ROOT / "sample" / "WindInput"
    sample_dst = stage / "sample" / "WindInput"
    sample_dst.mkdir(parents=True, exist_ok=True)
    for rel in [
        "wind_input.exe",
        "data/config.toml",
        "userdata/config.toml",
    ]:
        src = sample_src / rel
        dst = sample_dst / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dst)

    zip_path = WORKSPACE / "dist" / (package_name + ".zip")
    tmp_zip = zip_path.with_suffix(".zip.tmp")
    with zipfile.ZipFile(tmp_zip, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for path in sorted(stage.rglob("*")):
            rel = path.relative_to(stage)
            if (
                path.is_file()
                and path.name not in (
                    "TomlSidecar.toml",
                    "WindInput用户配置工具.toml",
                    "WindInput_ConfigTool.toml",
                    "selftest.log",
                )
                and "userdata/data" not in rel.as_posix()
                and "Backup" not in rel.parts
            ):
                zf.write(path, path.relative_to(stage.parent))
    os.replace(tmp_zip, zip_path)

    print(f"built: {exe}")
    print(f"package: {zip_path} ({zip_path.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
