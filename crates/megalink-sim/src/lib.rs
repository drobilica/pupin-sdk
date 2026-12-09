#![cfg(target_os = "linux")]

mod device;
mod fixtures;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(mut args: impl Iterator<Item = OsString>) -> std::io::Result<()> {
    if let Some(flag) = args.next() {
        if flag == "--build-ui" {
            let checkout = args
                .next()
                .ok_or_else(|| std::io::Error::other("missing pupinUI checkout"))?;
            let binary = build_ui(Path::new(&checkout)).map_err(std::io::Error::other)?;
            return device::run(
                [OsString::from("--ui"), binary.into_os_string()]
                    .into_iter()
                    .chain(args),
            );
        }
        return device::run(std::iter::once(flag).chain(args));
    }
    device::run(args)
}

pub fn build_ui(checkout: &Path) -> Result<PathBuf, String> {
    if !checkout.join("crates/pupinui/Cargo.toml").is_file() {
        return Err(format!(
            "pupinUI checkout not found at {}",
            checkout.display()
        ));
    }
    let output = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--no-default-features",
            "--bin",
            "pupinui",
            "--message-format=json",
        ])
        .current_dir(checkout)
        .output()
        .map_err(|error| format!("Cargo could not start: {error}"))?;
    let mut executable = None;
    let mut diagnostics = String::from_utf8_lossy(&output.stderr).into_owned();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        match message["reason"].as_str() {
            Some("compiler-artifact") if message["target"]["name"] == "pupinui" => {
                executable = message["executable"].as_str().map(PathBuf::from);
            }
            Some("compiler-message") => {
                if let Some(rendered) = message["message"]["rendered"].as_str() {
                    diagnostics.push_str(rendered);
                }
            }
            _ => {}
        }
    }
    if !output.status.success() {
        return Err(format!(
            "pupinUI build failed ({})\n{diagnostics}",
            output.status
        ));
    }
    executable.ok_or_else(|| "Cargo did not report a pupinUI executable".into())
}
