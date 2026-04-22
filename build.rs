use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cuda_root() -> Option<PathBuf> {
    if let Ok(v) = env::var("CUDA_PATH") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }

    let default = PathBuf::from(r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v13.2");
    default.exists().then_some(default)
}

fn quote_if_needed(path: &Path) -> String {
    let text = path.display().to_string();
    if text.contains(' ') {
        format!("\"{text}\"")
    } else {
        text
    }
}

fn find_msvc_bin(tool: &str) -> Option<PathBuf> {
    let root = PathBuf::from(
        r"C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Tools\MSVC",
    );
    let entries = fs::read_dir(root).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    versions.sort();
    versions.reverse();

    for version in versions {
        let bin = version.join("bin").join("Hostx64").join("x64").join(tool);
        if bin.exists() {
            return Some(bin);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=src/gpu/native_probe.cu");
    println!("cargo:rerun-if-env-changed=CUDA_PATH");
    println!("cargo:rerun-if-env-changed=RECOVERY_TOOL_GPU_SKIP_CUDA_BUILD");

    let skip = env::var("RECOVERY_TOOL_GPU_SKIP_CUDA_BUILD")
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);
    if skip {
        return;
    }

    let Some(cuda_root) = cuda_root() else {
        println!("cargo:warning=CUDA toolkit not found; skipping native CUDA probe build");
        return;
    };

    let nvcc = cuda_root.join("bin").join("nvcc.exe");
    if !nvcc.exists() {
        println!(
            "cargo:warning=nvcc not found at {}; skipping native CUDA probe build",
            nvcc.display()
        );
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let src = PathBuf::from("src").join("gpu").join("native_probe.cu");
    let obj = out_dir.join("native_probe.obj");
    let lib = out_dir.join("native_probe.lib");
    let cl = find_msvc_bin("cl.exe").expect("failed to locate MSVC cl.exe for nvcc host compiler");
    let lib_exe = find_msvc_bin("lib.exe").expect("failed to locate MSVC lib.exe archiver");

    let status = Command::new(&nvcc)
        .args([
            "-c",
            &src.display().to_string(),
            "-o",
            &obj.display().to_string(),
            "-ccbin",
            &cl.display().to_string(),
            "-allow-unsupported-compiler",
            "-Xcompiler",
            "/MD",
        ])
        .status();

    match status {
        Ok(status) if status.success() => {
            let lib_status = Command::new(&lib_exe)
                .args([
                    &format!("/OUT:{}", lib.display()),
                    &obj.display().to_string(),
                ])
                .status()
                .expect("failed launching lib.exe to archive native_probe.obj");
            if !lib_status.success() {
                panic!("lib.exe failed creating native_probe.lib with status {lib_status}");
            }

            println!("cargo:rustc-link-search=native={}", out_dir.display());
            println!("cargo:rustc-link-search=native={}", cuda_root.join("lib\\x64").display());
            println!("cargo:rustc-link-lib=static=native_probe");
            println!("cargo:rustc-link-lib=dylib=cudart");
        }
        Ok(status) => {
            panic!("nvcc failed building native_probe.cu with status {status}");
        }
        Err(err) => {
            panic!(
                "failed launching nvcc at {}: {}",
                quote_if_needed(&nvcc),
                err
            );
        }
    }
}
