pub mod agy_cli;
pub mod antigravity_sync;
pub mod linux_env;
pub mod models;
pub mod protocol;
pub mod session;
pub mod storage;
pub mod workspace;

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// Compiles a tiny standalone `std`-only Rust mock executable so tests exercise real native
    /// subprocess spawning, PID tracking, pipe flushing, and process termination identically on
    /// both Linux/Unix and Windows (`%TEMP%\*.exe`).
    pub fn compile_mock_agy(dir: &Path, stem: &str, rust_source: &str) -> PathBuf {
        let src_path = dir.join(format!("{stem}.rs"));
        std::fs::write(&src_path, rust_source).expect("failed writing mock rust source");
        let bin_name = if cfg!(windows) {
            format!("{stem}.exe")
        } else {
            stem.to_string()
        };
        let bin_path = dir.join(bin_name);
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let out = Command::new(rustc)
            .arg(&src_path)
            .arg("-o")
            .arg(&bin_path)
            .output()
            .expect("failed invoking rustc to build mock agy binary");
        assert!(
            out.status.success(),
            "rustc failed compiling mock {stem}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    }
}
