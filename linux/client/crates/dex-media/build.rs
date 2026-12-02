// Link the OS media libraries (the Linux equivalent of linking
// VideoToolbox/Metal/AVFoundation on macOS): libraries, not tools.
// Also compiles av_shim.c with the system C compiler against the real
// FFmpeg headers (no extra build crates).
use std::process::Command;

fn main() {
    for lib in ["avcodec", "avutil", "EGL", "GLESv2", "asound", "va", "va-drm"] {
        println!("cargo:rustc-link-lib={lib}");
    }

    // Optional devroot with -dev headers/libs extracted from .deb
    // packages (this VM has runtime FFmpeg 8 but only FFmpeg 6.1 -dev in
    // its apt suite; on a normal dev machine the system -dev packages
    // are used and DEX_DEVROOT stays unset).
    let devroot = std::env::var("DEX_DEVROOT").ok();
    if let Some(root) = &devroot {
        println!("cargo:rustc-link-search=native={root}/usr/lib/x86_64-linux-gnu");
    }

    let out_dir = std::env::var("OUT_DIR").unwrap();
    let obj = format!("{out_dir}/av_shim.o");
    let lib = format!("{out_dir}/libdexavshim.a");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut cmd = Command::new(&cc);
    cmd.args(["-O2", "-c", "src/av_shim.c", "-o", &obj]);
    if let Some(root) = &devroot {
        cmd.arg(format!("-I{root}/usr/include"));
        cmd.arg(format!("-I{root}/usr/include/x86_64-linux-gnu"));
    }
    let status = cmd.status().expect("failed to run C compiler for av_shim.c");
    assert!(status.success(), "av_shim.c compilation failed");
    let status = Command::new("ar")
        .args(["crus", &lib, &obj])
        .status()
        .expect("failed to run ar for av_shim");
    assert!(status.success(), "ar failed for av_shim");
    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static=dexavshim");
    println!("cargo:rerun-if-changed=src/av_shim.c");
}
