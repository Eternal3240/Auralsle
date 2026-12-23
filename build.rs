//! 把灵屿 AuraIsle 图标作为 RT_GROUP_ICON #1 编进 exe，供 LoadImageW(hInst, 1, ...) 取用。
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
        if let Ok(out) = Command::new(candidate).arg("--version").output() {
            if out.status.success() {
                return Some(PathBuf::from(candidate));
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(daozai_bundled_cpu_probe)");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=assets/auralsle.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "5.5.1".to_owned());
    let nums: Vec<u16> = version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .take(4)
        .filter_map(|s| s.parse::<u16>().ok())
        .collect();
    let (v0, v1, v2, v3) = (
        nums.first().copied().unwrap_or(5),
        nums.get(1).copied().unwrap_or(5),
        nums.get(2).copied().unwrap_or(0),
        nums.get(3).copied().unwrap_or(0),
    );
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_rc = manifest_dir
        .join("assets")
        .join("auralsle.ico")
        .to_string_lossy()
        .replace('\\', "/");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("auralsle_gen.rc");
    let rc_body = format!(
        "#pragma code_page(65001)\n\
1 ICON \"{icon_rc}\"\n\
1 VERSIONINFO\n\
 FILEVERSION {v0},{v1},{v2},{v3}\n\
 PRODUCTVERSION {v0},{v1},{v2},{v3}\n\
 FILEFLAGSMASK 0x3fL\n\
 FILEFLAGS 0x0L\n\
 FILEOS 0x40004L\n\
 FILETYPE 0x1L\n\
 FILESUBTYPE 0x0L\n\
BEGIN\n\
    BLOCK \"StringFileInfo\"\n\
    BEGIN\n\
        BLOCK \"080404b0\"\n\
        BEGIN\n\
            VALUE \"FileDescription\", \"灵屿 AuraIsle\"\n\
            VALUE \"InternalName\", \"AuraIsle\"\n\
            VALUE \"OriginalFilename\", \"AuraIsle.exe\"\n\
            VALUE \"ProductName\", \"灵屿 AuraIsle\"\n\
            VALUE \"ProductVersion\", \"{version}\"\n\
            VALUE \"FileVersion\", \"{version}\"\n\
        END\n\
    END\n\
    BLOCK \"VarFileInfo\"\n\
    BEGIN\n\
        VALUE \"Translation\", 0x0804, 1200\n\
    END\n\
END\n"
    );
    fs::write(&rc_path, rc_body).expect("写入生成的版本资源脚本失败");
    let out = out_dir.join("auralsle.res");
    let mut ok = false;
    if let Some(rc) = find_rc() {
        let status = Command::new(&rc)
            .arg("/nologo")
            .arg("/fo")
            .arg(&out)
            .arg(&rc_path)
            .status();
        ok = status.map(|s| s.success()).unwrap_or(false);
        if !ok {
            println!("cargo:warning=rc.exe 编译版本资源失败，尝试 windres");
        }
    } else {
        println!("cargo:warning=rc.exe 未找到，尝试 windres 编译图标与版本资源");
    }
    if !ok {
        if let Some(windres) = find_windres() {
            let obj = out_dir.join("auralsle_res.o");
            let status = Command::new(&windres)
                .arg("-i")
                .arg(&rc_path)
                .arg("-o")
                .arg(&obj)
                .status();
            ok = status.map(|s| s.success()).unwrap_or(false);
            if ok {
                println!("cargo:rustc-link-arg={}", obj.display());
                return;
            }
        }
        println!("cargo:warning=rc.exe 与 windres 均不可用或编译失败，跳过图标资源");
        return;
    }
    println!("cargo:rustc-link-arg={}", out.display());
}
