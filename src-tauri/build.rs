use std::path::PathBuf;
use std::process::Command;

fn compile_macos_sfspeech_bridge() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") { return; }
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let src = manifest_dir.join("objc/sfspeech_stt.m");
    let obj = out_dir.join("sfspeech_stt.o");
    let lib = out_dir.join("libsubcore_sfspeech_stt.a");
    println!("cargo:rerun-if-changed=objc/sfspeech_stt.m");

    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output().ok().filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let fb = "/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk";
            std::path::Path::new(fb).is_dir().then(|| fb.to_string())
        });

    let mut cc = Command::new("clang");
    cc.args(["-c", "-fobjc-arc", "-O2", "-mmacosx-version-min=14.0", "-Wall", "-Wextra"]);
    if let Some(sdk) = sdk { cc.arg("-isysroot").arg(sdk); }
    let cc_out = cc.arg(&src).arg("-o").arg(&obj).output().expect("clang failed");
    assert!(cc_out.status.success(), "clang failed:\n{}", String::from_utf8_lossy(&cc_out.stderr));

    let ar_out = Command::new("ar").args(["rcs"]).arg(&lib).arg(&obj).output().expect("ar failed");
    assert!(ar_out.status.success(), "ar failed:\n{}", String::from_utf8_lossy(&ar_out.stderr));

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=subcore_sfspeech_stt");
    for fw in ["Speech", "AVFoundation", "Foundation"] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs/heads/main");
    let sha = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output().ok().filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=SUBCORE_GIT_SHA={sha}");
    compile_macos_sfspeech_bridge();
    tauri_build::build()
}
