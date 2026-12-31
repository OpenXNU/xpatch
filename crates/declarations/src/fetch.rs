use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::Command;

/// Names, versions and checksums of the framework crates of objc2.
const CRATES: &str = include_str!("crates.txt");
const SERVER: &str = "https://static.crates.io/crates";
const PARALLEL_DOWNLOADS: &str = "8";

/// Downloads the crates and unpacks them into the directory.
pub fn fetch(out: &Path) -> Result<()> {
    let crates: Vec<(&str, &str)> =
        CRATES.lines().filter_map(|line| line.split_once(' ')).collect();
    let mut curl = Command::new("curl");
    curl.args(["--fail", "--silent", "--show-error", "--location", "--retry", "3"]);
    curl.args(["--parallel", "--parallel-max", PARALLEL_DOWNLOADS]);
    for (name, _) in &crates {
        let (package, _) = name.rsplit_once('-').context("version of a crate")?;
        curl.arg(format!("{SERVER}/{package}/{name}.crate")).arg("-o").arg(out.join(name));
    }
    run(&mut curl)?;
    for (name, checksum) in crates {
        let path = out.join(name);
        let data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let found: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        ensure!(found == checksum, "{name} has the wrong checksum");
        fs::remove_file(&path)?;
        let archive = out.join(format!("{name}.crate"));
        fs::write(&archive, data)?;
        run(Command::new("tar").arg("xzf").arg(&archive).arg("-C").arg(out))?;
        fs::remove_file(&archive)?;
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command.status().with_context(|| format!("run {name}"))?;
    ensure!(status.success(), "{name} failed");
    Ok(())
}
