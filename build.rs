//! 把岛仔图标作为 RT_GROUP_ICON #1 编进 exe，供 LoadImageW(hInst, 1, ...) 取用。
//! 不引入额外依赖：直接调用 Windows SDK 的 rc.exe，把 .res 交给链接器。

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    let roots = [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ];
    let mut found: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let rc = dir.join("x64").join("rc.exe");
            if rc.exists() {
                found.push(rc);
            }
        }
    }
    found.sort();
    found.pop()
}

/// 找不到 Windows SDK 的 rc.exe 时，回退到 MinGW 的 windres.exe（语法兼容，能编图标与版本资源）。
fn find_windres() -> Option<PathBuf> {
    for candidate in ["windres", "windres.exe"] {
        if let Ok(path) = Command::new(candidate).arg("--version").output() {
            if path.status.success() {
                // 直接以名字调用，交给 PATH 解析（MinGW 环境已把 windres 放进 PATH）。
                return Some(PathBuf::from(candidate));
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/auralsle.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("auralsle.res");
    let mut ok = false;
    if let Some(rc) = find_rc() {
        let status = Command::new(&rc)
            .arg("/nologo")
            .arg("/fo")
            .arg(&out)
            .arg("app.rc")
            .status();
        ok = status.map(|s| s.success()).unwrap_or(false);
        if !ok {
            println!("cargo:warning=rc.exe 编译 app.rc 失败，尝试 windres");
        }
    } else {
        println!("cargo:warning=rc.exe 未找到，回退 windres 编译图标与版本资源");
    }
    if !ok {
        if let Some(windres) = find_windres() {
            // windres 生成 COFF 对象文件（.o），MinGW 链接器直接识别；.res 是二进制资源格式，gcc 不认。
            let obj = PathBuf::from(env::var("OUT_DIR").unwrap()).join("auralsle_res.o");
            let status = Command::new(&windres)
                .arg("-i")
                .arg("app.rc")
                .arg("-o")
                .arg(&obj)
                .status();
            ok = status.map(|s| s.success()).unwrap_or(false);
            if ok {
                println!("cargo:rustc-link-arg={}", obj.display());
                return;
            }
        }
        if !ok {
            println!("cargo:warning=windres 编译 app.rc 也失败，跳过图标资源");
            return;
        }
    }
    println!("cargo:rustc-link-arg={}", out.display());
}
