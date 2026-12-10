//! Keeping an install current. The published version is the one in the
//! plugin manifest of the repository's main branch, the same place the
//! installers (install.ps1, install.sh) take the binary from; `docpack update`
//! replaces this executable with that binary once it has run and said the
//! version it should. Claude Code's plugin copy is Claude Code's to update:
//! for it the command says how instead of touching it.
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const RAW: &str = "https://raw.githubusercontent.com/xskyofx-lang/docpack/main";
/// How long a checked version is trusted before asking again: the session
/// hook runs at every session and must not go to the network each time.
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// A version as numbers (0.4.15 -> [0, 4, 15]); anything else sorts lowest.
fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches('v').split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

pub fn newer(theirs: &str, mine: &str) -> bool {
    parts(theirs) > parts(mine)
}

/// The body of an https URL, through the system's curl (Windows 10 and later,
/// Linux and macOS ship it), within `seconds`.
fn fetch(url: &str, seconds: u64, to: Option<&Path>) -> Result<Vec<u8>, String> {
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = std::process::Command::new(curl);
    cmd.args(["-fsSL", "--max-time", &seconds.to_string(), url]);
    if let Some(path) = to { cmd.arg("-o").arg(path); }
    let out = cmd.output().map_err(|e| format!("no se pudo ejecutar {curl}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{curl} no pudo descargar {url}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// The version published on main.
pub fn latest(seconds: u64) -> Result<String, String> {
    let body = fetch(&format!("{RAW}/plugins/claude-code/.claude-plugin/plugin.json"), seconds, None)?;
    let manifest: serde_json::Value = serde_json::from_slice(&body).map_err(|e| format!("manifiesto publicado ilegible: {e}"))?;
    manifest["version"].as_str().map(str::to_string).ok_or("el manifiesto publicado no dice su versión".into())
}

/// The published version, asked at most once a day: the answer is kept in
/// the temp folder with the time it was asked. A failure is kept too, so an
/// offline machine is not delayed at every session.
pub fn latest_cached() -> Option<String> {
    let file = std::env::temp_dir().join("docpack-latest-version.txt");
    let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < CHECK_EVERY);
    if fresh {
        let kept = std::fs::read_to_string(&file).ok()?;
        return (!kept.trim().is_empty()).then(|| kept.trim().to_string());
    }
    let found = latest(4).ok();
    let _ = std::fs::write(&file, found.as_deref().unwrap_or(""));
    found
}

/// Where main keeps the binary for this system, as the installers download it.
fn binary_url() -> Result<String, String> {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => return Ok(format!("{RAW}/plugins/claude-code/bin/docpack.exe")),
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "x86_64") => "macos-x64",
        ("macos", "aarch64") => "macos-arm64",
        (os, arch) => return Err(format!("no hay binario publicado para {os} {arch}")),
    };
    Ok(format!("{RAW}/plugins/claude-code/native/{platform}/docpack"))
}

/// This executable is the copy of a Claude Code plugin: inside the plugin
/// folder Claude Code says, or in its plugins cache.
fn in_claude_plugin(exe: &Path) -> bool {
    if let Some(root) = std::env::var_os("CLAUDE_PLUGIN_ROOT").and_then(|r| PathBuf::from(r).canonicalize().ok()) {
        if exe.starts_with(&root) { return true }
    }
    let parts: Vec<String> = exe.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    parts.windows(2).any(|w| w[0] == ".claude" && w[1] == "plugins")
}

pub const PLUGIN_UPDATE: &str = "claude plugin marketplace update docpack y después claude plugin update docpack@docpack (o actívale la actualización automática en /plugin › Marketplaces)";

/// `docpack update [--check]`.
pub fn run(check_only: bool) -> Result<String, String> {
    let mine = docpack::VERSION;
    let theirs = latest(20)?;
    if !newer(&theirs, mine) {
        return Ok(format!("DocPack {mine} está al día (publicada: {theirs})."));
    }
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| format!("no sé dónde está este ejecutable: {e}"))?;
    if in_claude_plugin(&exe) {
        return Ok(format!("Hay DocPack {theirs} (este plugin es {mine}). Claude Code actualiza sus plugins: {PLUGIN_UPDATE}."));
    }
    if check_only {
        return Ok(format!("Hay DocPack {theirs} (esta instalación es {mine}): corre docpack update."));
    }
    let download = exe.with_file_name(if cfg!(windows) { "docpack.exe.download" } else { "docpack.download" });
    fetch(&binary_url()?, 300, Some(&download))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&download, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    // The download replaces nothing until it runs and says the version main announced.
    let said = std::process::Command::new(&download).arg("--version").output().map_err(|e| format!("el binario descargado no arranca: {e}"))?;
    let said = String::from_utf8_lossy(&said.stdout).trim().trim_start_matches("docpack").trim().to_string();
    if said != theirs {
        let _ = std::fs::remove_file(&download);
        return Err(format!("el binario descargado dice {said:?} y se esperaba {theirs}: no se instaló"));
    }
    // A running executable cannot be overwritten on Windows but can be renamed:
    // this one steps aside and the old copies nothing runs any more are deleted.
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or("docpack").to_string();
    let aside = exe.with_file_name(format!("{name}.old-{stamp}"));
    std::fs::rename(&exe, &aside).map_err(|e| format!("no se pudo apartar {}: {e}", exe.display()))?;
    if let Err(e) = std::fs::rename(&download, &exe) {
        let _ = std::fs::rename(&aside, &exe);
        return Err(format!("no se pudo poner la nueva versión en {}: {e}", exe.display()));
    }
    if let Some(dir) = exe.parent() {
        for old in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if old.file_name().to_string_lossy().starts_with(&format!("{name}.old-")) { let _ = std::fs::remove_file(old.path()); }
        }
    }
    Ok(format!("DocPack actualizado de {mine} a {theirs} en {}.", exe.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_versions_as_numbers() {
        assert!(newer("0.4.16", "0.4.15"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(!newer("0.4.15", "0.4.15"));
        assert!(!newer("0.4.9", "0.4.15"));
        assert!(!newer("", "0.4.15"));
    }
    #[test]
    fn knows_a_claude_code_plugin_copy() {
        assert!(in_claude_plugin(Path::new("/home/a/.claude/plugins/cache/docpack/bin/docpack")));
        assert!(!in_claude_plugin(Path::new("/home/a/.local/bin/docpack")));
    }
}
