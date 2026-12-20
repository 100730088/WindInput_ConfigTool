use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-changed=assets/app-icon.png");
    println!("cargo:rerun-if-env-changed=WINDRES");

    // 只有 Windows 目标才有 Win32 图标资源；其它目标跳过即可。
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icon = manifest.join("assets/app-icon.ico");
    if !icon.is_file() {
        println!("cargo:warning=未找到 assets/app-icon.ico，EXE 图标跳过");
        return;
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let rc = out.join("app-icon.rc");
    let res = out.join("app-icon.res");
    // 资源编译器对反斜杠敏感，rc 字符串里统一用正斜杠的绝对路径。
    let icon_path = icon.to_string_lossy().replace('\\', "/");
    fs::write(&rc, format!("1 ICON \"{}\"\n", icon_path)).expect("写入图标 rc 失败");

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(w) = env::var_os("WINDRES") {
        candidates.push(PathBuf::from(w));
    }
    candidates.push(PathBuf::from("windres"));
    candidates.push(PathBuf::from(
        r"D:\WorkBuddy\toolchains\mingw\mingw64\bin\windres.exe",
    ));

    let mut failures = Vec::new();
    for windres in candidates {
        let result = Command::new(&windres)
            .arg("-i")
            .arg(&rc)
            .arg("-o")
            .arg(&res)
            .arg("-O")
            .arg("coff")
            .status();
        match result {
            Ok(status) if status.success() => {
                let arg = res.to_string_lossy().replace('\\', "/");
                println!("cargo:rustc-link-arg={arg}");
                return;
            }
            Ok(status) => {
                println!(
                    "cargo:warning=windres 编译图标资源失败（{}）：{status}",
                    windres.display()
                );
                return;
            }
            Err(err) => failures.push(format!("{}: {err}", windres.display())),
        }
    }

    println!(
        "cargo:warning=找不到 windres，EXE 图标未嵌入（{}）；可设置 WINDRES 指向 windres.exe",
        failures.join("；")
    );
}
