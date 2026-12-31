//! Module Registry
//!
//! High-level module registry API for discovering, installing, updating,
//! and removing modules. Wraps blvm-node module registry functionality.
//!
//! **Trust:** Use HTTPS registry URLs and a host you trust. The client enforces timeouts and
//! response size limits; archive extraction uses safe path semantics under a destination directory.
//! HTTPS pinning and organization allowlists are operator policy, not enforced here.

use crate::composition::types::*;
use blvm_node::module::registry::{
    DiscoveredModule as RefDiscoveredModule, ModuleDependencies as RefModuleDependencies,
    ModuleDiscovery as RefModuleDiscovery,
};
use blvm_node::module::traits::ModuleError as RefModuleError;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(feature = "registry", feature = "git"))]
use std::sync::atomic::{AtomicU64, Ordering};

const SOURCE_FILE: &str = ".blvm-source.json";
#[cfg(any(feature = "registry", feature = "git"))]
static INSTALL_NONCE: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "registry")]
const REGISTRY_HTTP_TIMEOUT_SECS: u64 = 120;
#[cfg(feature = "registry")]
const REGISTRY_INDEX_MAX_BYTES: usize = 4 * 1024 * 1024;
#[cfg(feature = "registry")]
const REGISTRY_DOWNLOAD_MAX_BYTES: usize = 64 * 1024 * 1024;

/// Accept only one normal path component for a module directory name.
pub(crate) fn module_dir_name(name: &str) -> Result<&str> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.chars().any(|c| c.is_control())
        || Path::new(name).is_absolute()
    {
        return Err(CompositionError::InstallationFailed(format!(
            "Invalid module directory name: {name:?}"
        )));
    }
    Ok(name)
}

#[cfg(feature = "git")]
fn git_module_dir_name(url: &str) -> Result<String> {
    let trimmed = url.trim_end_matches('/');
    let last = trimmed
        .rsplit(['/', ':'])
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or("");
    let stripped = last.strip_suffix(".git").unwrap_or(last);
    Ok(module_dir_name(stripped)?.to_string())
}

#[cfg(any(feature = "registry", feature = "git"))]
fn contained_module_dir(modules_dir: &Path, name: &str) -> Result<PathBuf> {
    let name = module_dir_name(name)?;
    fs::create_dir_all(modules_dir).map_err(CompositionError::IoError)?;
    let root = modules_dir
        .canonicalize()
        .map_err(CompositionError::IoError)?;
    let dest = root.join(name);
    if dest == root || !dest.starts_with(&root) {
        return Err(CompositionError::InstallationFailed(format!(
            "Module path escapes modules directory: {name}"
        )));
    }
    Ok(dest)
}

fn assert_inside_modules_dir(modules_dir: &Path, dir: &Path) -> Result<PathBuf> {
    let root = modules_dir
        .canonicalize()
        .map_err(CompositionError::IoError)?;
    let resolved = dir.canonicalize().map_err(CompositionError::IoError)?;
    if resolved == root || !resolved.starts_with(&root) {
        return Err(CompositionError::InstallationFailed(format!(
            "Module directory is outside modules directory: {}",
            dir.display()
        )));
    }
    Ok(resolved)
}

#[cfg(any(feature = "registry", feature = "git"))]
fn unique_sibling(modules_dir: &Path, name: &str, kind: &str) -> PathBuf {
    let nonce = INSTALL_NONCE.fetch_add(1, Ordering::Relaxed);
    modules_dir.join(format!(".{name}.{kind}-{nonce}"))
}

#[cfg(any(feature = "registry", feature = "git"))]
fn swap_into_place(modules_dir: &Path, name: &str, tmp: &Path) -> Result<PathBuf> {
    let dest = contained_module_dir(modules_dir, name)?;
    let backup = unique_sibling(modules_dir, name, "bak");
    let had_dest = dest.exists();
    if had_dest {
        fs::rename(&dest, &backup).map_err(CompositionError::IoError)?;
    }
    if let Err(err) = fs::rename(tmp, &dest) {
        if had_dest {
            let _ = fs::rename(&backup, &dest);
        }
        let _ = fs::remove_dir_all(tmp);
        return Err(CompositionError::IoError(err));
    }
    if had_dest {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(dest)
}

#[cfg(feature = "registry")]
fn url_scheme_allowed(url: &str, allow_insecure_http: bool) -> Result<()> {
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    if scheme == "https" || (allow_insecure_http && scheme == "http") {
        Ok(())
    } else {
        Err(CompositionError::InstallationFailed(format!(
            "Registry URL must use https (got {url})"
        )))
    }
}

#[cfg(feature = "registry")]
fn registry_http_client(allow_insecure_http: bool) -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(REGISTRY_HTTP_TIMEOUT_SECS))
        .connect_timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            match url_scheme_allowed(attempt.url().as_str(), allow_insecure_http) {
                Ok(()) => attempt.follow(),
                Err(_) => attempt.error("redirect to disallowed URL scheme"),
            }
        }))
        .build()
        .map_err(|e| {
            CompositionError::InstallationFailed(format!("Failed to build HTTP client: {e}"))
        })
}

#[cfg(feature = "registry")]
fn fetch_capped(
    client: &reqwest::blocking::Client,
    url: &str,
    max: usize,
    allow_insecure_http: bool,
    label: &str,
) -> Result<Vec<u8>> {
    use std::io::Read;

    url_scheme_allowed(url, allow_insecure_http)?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| CompositionError::InstallationFailed(format!("{label} fetch failed: {e}")))?;
    let resp = resp
        .error_for_status()
        .map_err(|e| CompositionError::InstallationFailed(format!("{label} HTTP error: {e}")))?;
    if let Some(len) = resp.content_length()
        && len > max as u64
    {
        return Err(CompositionError::InstallationFailed(format!(
            "{label} response too large: {len} bytes (max {max})"
        )));
    }
    let mut bytes = Vec::new();
    resp.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| CompositionError::InstallationFailed(format!("{label} read failed: {e}")))?;
    if bytes.len() > max {
        return Err(CompositionError::InstallationFailed(format!(
            "{label} response too large: more than {max} bytes"
        )));
    }
    Ok(bytes)
}

/// Limits for DoS protection when unpacking registry `.tar.gz` archives.
#[cfg(feature = "registry")]
const MAX_TAR_ENTRIES: usize = 100_000;
#[cfg(feature = "registry")]
const MAX_TAR_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
#[cfg(feature = "registry")]
const MAX_TAR_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

/// Extract a gzip-compressed tar into `dest_dir` without invoking the system `tar` binary.
/// Uses [`tar::Entry::unpack_in`] so paths cannot escape `dest_dir` (rejects `..` and absolute paths).
#[cfg(feature = "registry")]
fn extract_tar_gz_safe(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    use flate2::read::GzDecoder;
    use std::fs::File;
    use tar::Archive;

    let file = File::open(archive_path)
        .map_err(|e| CompositionError::InstallationFailed(format!("Open module archive: {e}")))?;
    let dec = GzDecoder::new(file);
    let mut archive = Archive::new(dec);
    let mut count = 0usize;
    let mut total = 0u64;
    for entry in archive
        .entries()
        .map_err(|e| CompositionError::InstallationFailed(format!("Read tar archive: {e}")))?
    {
        let mut entry =
            entry.map_err(|e| CompositionError::InstallationFailed(format!("Tar entry: {e}")))?;
        count += 1;
        if count > MAX_TAR_ENTRIES {
            return Err(CompositionError::InstallationFailed(format!(
                "Too many files in module archive (max {MAX_TAR_ENTRIES})"
            )));
        }
        let size = entry.size();
        if size > MAX_TAR_ENTRY_BYTES {
            return Err(CompositionError::InstallationFailed(format!(
                "Module archive member too large: {size} bytes (max {MAX_TAR_ENTRY_BYTES})"
            )));
        }
        total = total.saturating_add(size);
        if total > MAX_TAR_TOTAL_BYTES {
            return Err(CompositionError::InstallationFailed(format!(
                "Module archive extracted size exceeds {MAX_TAR_TOTAL_BYTES} bytes"
            )));
        }
        entry
            .unpack_in(dest_dir)
            .map_err(|e| CompositionError::InstallationFailed(format!("Extract failed: {e}")))?;
    }
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ModuleSourceFile {
    source: String, // "registry" | "git"
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<String>,
}

#[cfg(feature = "registry")]
fn write_source_file(dir: &Path, source: &str, url: &str) -> Result<()> {
    let path = dir.join(SOURCE_FILE);
    let content = ModuleSourceFile {
        source: source.to_string(),
        url: url.to_string(),
        tag: None,
    };
    let json = serde_json::to_string_pretty(&content)
        .map_err(|e| CompositionError::SerializationError(e.to_string()))?;
    fs::write(&path, json).map_err(CompositionError::IoError)?;
    Ok(())
}

#[cfg(feature = "git")]
fn write_source_file_git(dir: &Path, url: &str, tag: Option<&str>) -> Result<()> {
    let path = dir.join(SOURCE_FILE);
    let content = ModuleSourceFile {
        source: "git".to_string(),
        url: url.to_string(),
        tag: tag.map(String::from),
    };
    let json = serde_json::to_string_pretty(&content)
        .map_err(|e| CompositionError::SerializationError(e.to_string()))?;
    fs::write(&path, json).map_err(CompositionError::IoError)?;
    Ok(())
}

fn read_source_file(dir: &Path) -> Result<Option<ModuleSourceFile>> {
    let path = dir.join(SOURCE_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read_to_string(&path).map_err(CompositionError::IoError)?;
    let parsed: ModuleSourceFile = serde_json::from_str(&content)
        .map_err(|e| CompositionError::SerializationError(e.to_string()))?;
    Ok(Some(parsed))
}

/// Module registry for managing module lifecycle
pub struct ModuleRegistry {
    /// Base directory for modules
    modules_dir: PathBuf,
    /// Discovered modules cache (manifest index)
    discovered: Vec<ModuleInfo>,
    /// Cached discovery snapshot for dependency resolution (REV-S-03/04)
    discovered_raw: Vec<RefDiscoveredModule>,
    /// Allow `http://` registry and download URLs. Default is HTTPS only.
    allow_insecure_http: bool,
}

impl ModuleRegistry {
    /// Create a new module registry
    pub fn new<P: AsRef<Path>>(modules_dir: P) -> Self {
        Self {
            modules_dir: modules_dir.as_ref().to_path_buf(),
            discovered: Vec::new(),
            discovered_raw: Vec::new(),
            allow_insecure_http: false,
        }
    }

    /// Allow plaintext HTTP registry and download URLs.
    pub fn set_allow_insecure_http(&mut self, allow: bool) {
        self.allow_insecure_http = allow;
    }

    /// Discover available modules in the modules directory
    pub fn discover_modules(&mut self) -> Result<Vec<ModuleInfo>> {
        let discovery = RefModuleDiscovery::new(&self.modules_dir);
        let discovered = discovery
            .discover_modules()
            .map_err(|e: RefModuleError| CompositionError::from(e))?;

        self.discovered_raw = discovered;
        self.discovered = self.discovered_raw.iter().map(ModuleInfo::from).collect();

        Ok(self.discovered.clone())
    }

    /// Get module by name and optional version
    pub fn get_module(&self, name: &str, version: Option<&str>) -> Result<ModuleInfo> {
        let module = self
            .discovered
            .iter()
            .find(|m| m.name == name && version.is_none_or(|v| m.version == v))
            .ok_or_else(|| {
                let msg = if let Some(v) = version {
                    format!("Module {name} version {v} not found")
                } else {
                    format!("Module {name} not found")
                };
                CompositionError::ModuleNotFound(msg)
            })?;

        Ok(module.clone())
    }

    /// Install module from source
    pub fn install_module(&mut self, source: ModuleSource) -> Result<ModuleInfo> {
        match source {
            ModuleSource::Path(path) => {
                // Validate path exists
                if !path.exists() {
                    return Err(CompositionError::InstallationFailed(format!(
                        "Module path does not exist: {path:?}"
                    )));
                }

                // Validate the module at the source path, then refresh the registry index.
                let discovery = RefModuleDiscovery::new(&path);
                let discovered = discovery
                    .discover_modules()
                    .map_err(CompositionError::from)?;

                if discovered.is_empty() {
                    return Err(CompositionError::InstallationFailed(
                        "No module found at path".to_string(),
                    ));
                }

                self.discover_modules()?;

                Ok(ModuleInfo::from(&discovered[0]))
            }
            ModuleSource::Registry { url, name } => {
                self.install_from_registry(&url, name.as_deref(), None)
            }
            ModuleSource::Git { url, tag } => self.install_from_git(&url, tag.as_deref()),
        }
    }

    /// Update module to new version (re-pull from git if from git, else re-download from registry)
    pub fn update_module(&mut self, name: &str, new_version: Option<&str>) -> Result<ModuleInfo> {
        #[cfg(not(any(feature = "git", feature = "registry")))]
        let _ = new_version;
        let name = module_dir_name(name)?;
        let current = self.get_module(name, None)?;
        let dir = current.directory.as_ref().ok_or_else(|| {
            CompositionError::InstallationFailed("Module has no directory".to_string())
        })?;
        let dir = assert_inside_modules_dir(&self.modules_dir, dir)?;

        if let Some(source_file) = read_source_file(&dir)? {
            match source_file.source.as_str() {
                "git" => {
                    #[cfg(feature = "git")]
                    {
                        self.update_module_from_git(name, new_version)?;
                        return self.get_module(name, None);
                    }
                    #[cfg(not(feature = "git"))]
                    {
                        return Err(CompositionError::InstallationFailed(
                            "Module update from git requires 'git' feature".to_string(),
                        ));
                    }
                }
                "registry" => {
                    #[cfg(feature = "registry")]
                    {
                        self.install_from_registry(&source_file.url, Some(name), new_version)?;
                        return self.get_module(name, None);
                    }
                    #[cfg(not(feature = "registry"))]
                    {
                        return Err(CompositionError::InstallationFailed(
                            "Module update from registry requires 'registry' feature".to_string(),
                        ));
                    }
                }
                _ => {}
            }
        }

        // Fallback: try git if .git exists (legacy installs without .blvm-source.json)
        let git_dir = dir.join(".git");
        if git_dir.exists() {
            #[cfg(feature = "git")]
            {
                self.update_module_from_git(name, new_version)?;
                return self.get_module(name, None);
            }
        }

        Err(CompositionError::InstallationFailed(
            "Module has no install source (.blvm-source.json). Reinstall from registry or git."
                .to_string(),
        ))
    }

    #[cfg(feature = "registry")]
    fn install_from_registry(
        &mut self,
        url: &str,
        name: Option<&str>,
        version: Option<&str>,
    ) -> Result<ModuleInfo> {
        if let Some(n) = name {
            module_dir_name(n)?;
        }
        let client = registry_http_client(self.allow_insecure_http)?;
        let index_bytes = fetch_capped(
            &client,
            url,
            REGISTRY_INDEX_MAX_BYTES,
            self.allow_insecure_http,
            "Registry index",
        )?;
        let index: serde_json::Value = serde_json::from_slice(&index_bytes).map_err(|e| {
            CompositionError::InstallationFailed(format!("Registry JSON parse failed: {e}"))
        })?;

        let modules = index
            .get("modules")
            .and_then(|m| m.as_array())
            .ok_or_else(|| {
                CompositionError::InstallationFailed("Registry missing 'modules' array".to_string())
            })?;

        if modules.is_empty() {
            return Err(CompositionError::InstallationFailed(
                "Registry has no modules".to_string(),
            ));
        }

        let selected = if let Some(n) = name {
            modules
                .iter()
                .find(|m| {
                    m.get("name").and_then(|v| v.as_str()) == Some(n)
                        && version.is_none_or(|wanted| {
                            m.get("version").and_then(|v| v.as_str()) == Some(wanted)
                        })
                })
                .ok_or_else(|| {
                    CompositionError::InstallationFailed(match version {
                        Some(v) => format!("Module '{n}' version '{v}' not found in registry"),
                        None => format!("Module '{n}' not found in registry"),
                    })
                })?
        } else {
            &modules[0]
        };

        let first = selected;
        let name = first.get("name").and_then(|n| n.as_str()).ok_or_else(|| {
            CompositionError::InstallationFailed("Module missing 'name'".to_string())
        })?;
        let name = module_dir_name(name)?;
        let download_url = first
            .get("download_url")
            .or_else(|| first.get("url"))
            .and_then(|u| u.as_str())
            .ok_or_else(|| {
                CompositionError::InstallationFailed("Module missing download_url".to_string())
            })?;

        let bytes = fetch_capped(
            &client,
            download_url,
            REGISTRY_DOWNLOAD_MAX_BYTES,
            self.allow_insecure_http,
            "Module archive",
        )?;

        fs::create_dir_all(&self.modules_dir).map_err(CompositionError::IoError)?;
        let tmp = unique_sibling(&self.modules_dir, name, "install");
        fs::create_dir_all(&tmp).map_err(CompositionError::IoError)?;
        let archive_path = tmp.join("module.tar.gz");
        if let Err(err) = fs::write(&archive_path, &bytes) {
            let _ = fs::remove_dir_all(&tmp);
            return Err(CompositionError::IoError(err));
        }
        if let Err(err) = extract_tar_gz_safe(&archive_path, &tmp) {
            let _ = fs::remove_dir_all(&tmp);
            return Err(err);
        }
        fs::remove_file(&archive_path).ok();
        let dest_dir = match swap_into_place(&self.modules_dir, name, &tmp) {
            Ok(dest) => dest,
            Err(err) => {
                let _ = fs::remove_dir_all(&tmp);
                return Err(err);
            }
        };

        self.discover_modules()?;
        let info = self.get_module(name, None)?;
        let dir = info.directory.as_ref().unwrap_or(&dest_dir);
        write_source_file(dir, "registry", url)?;
        Ok(info)
    }

    #[cfg(not(feature = "registry"))]
    fn install_from_registry(
        &mut self,
        _url: &str,
        _name: Option<&str>,
        _version: Option<&str>,
    ) -> Result<ModuleInfo> {
        Err(CompositionError::InstallationFailed(
            "Registry installation requires 'registry' feature (reqwest)".to_string(),
        ))
    }

    #[cfg(feature = "git")]
    fn install_from_git(&mut self, url: &str, tag: Option<&str>) -> Result<ModuleInfo> {
        let repo_name = git_module_dir_name(url)?;
        fs::create_dir_all(&self.modules_dir).map_err(CompositionError::IoError)?;
        let tmp = unique_sibling(&self.modules_dir, &repo_name, "install");

        let mut builder = git2::build::RepoBuilder::new();
        if let Some(t) = tag {
            builder.branch(t);
        }
        if let Err(err) = builder.clone(url, &tmp) {
            let _ = fs::remove_dir_all(&tmp);
            return Err(CompositionError::InstallationFailed(format!(
                "Git clone failed: {err}"
            )));
        }

        let dest_dir = match swap_into_place(&self.modules_dir, &repo_name, &tmp) {
            Ok(dest) => dest,
            Err(err) => {
                let _ = fs::remove_dir_all(&tmp);
                return Err(err);
            }
        };
        write_source_file_git(&dest_dir, url, tag)?;
        self.discover_modules()?;
        self.get_module(&repo_name, None)
    }

    #[cfg(not(feature = "git"))]
    fn install_from_git(&mut self, _url: &str, _tag: Option<&str>) -> Result<ModuleInfo> {
        Err(CompositionError::InstallationFailed(
            "Git installation requires 'git' feature (git2)".to_string(),
        ))
    }

    #[cfg(feature = "git")]
    fn update_module_from_git(&mut self, name: &str, new_version: Option<&str>) -> Result<()> {
        let current = self.get_module(name, None)?;
        let dir = current.directory.as_ref().ok_or_else(|| {
            CompositionError::InstallationFailed("Module has no directory".to_string())
        })?;
        let dir = assert_inside_modules_dir(&self.modules_dir, dir)?;

        let repo = git2::Repository::open(&dir)
            .map_err(|e| CompositionError::InstallationFailed(format!("Git open failed: {e}")))?;
        let mut remote = repo.find_remote("origin").map_err(|e| {
            CompositionError::InstallationFailed(format!("Git remote origin not found: {e}"))
        })?;
        let refspecs: &[&str] = &[];
        remote
            .fetch(refspecs, None, None)
            .map_err(|e| CompositionError::InstallationFailed(format!("Git fetch failed: {e}")))?;

        let oid = if let Some(version) = new_version {
            let spec = format!("refs/tags/{version}");
            if let Ok(reference) = repo.find_reference(&spec) {
                reference.target().ok_or_else(|| {
                    CompositionError::InstallationFailed("Invalid tag reference".to_string())
                })?
            } else {
                repo.revparse_single(version)
                    .map_err(|e| {
                        CompositionError::InstallationFailed(format!(
                            "Git revision '{version}' not found: {e}"
                        ))
                    })?
                    .id()
            }
        } else {
            let fetch_head = repo.find_reference("FETCH_HEAD").map_err(|e| {
                CompositionError::InstallationFailed(format!("FETCH_HEAD failed: {e}"))
            })?;
            fetch_head.target().ok_or_else(|| {
                CompositionError::InstallationFailed("Invalid FETCH_HEAD".to_string())
            })?
        };
        let obj = repo.find_object(oid, None).map_err(|e| {
            CompositionError::InstallationFailed(format!("Find object failed: {e}"))
        })?;
        repo.checkout_tree(&obj, None).map_err(|e| {
            CompositionError::InstallationFailed(format!("Checkout tree failed: {e}"))
        })?;
        repo.set_head_detached(oid)
            .map_err(|e| CompositionError::InstallationFailed(format!("Checkout failed: {e}")))?;

        self.discover_modules()?;
        Ok(())
    }

    /// Remove module from disk.
    /// Callers with a running node should stop the module first via `ModuleLifecycle::stop_module`.
    pub fn remove_module(&mut self, name: &str) -> Result<()> {
        let name = module_dir_name(name)?;
        let module = self.get_module(name, None)?;

        if let Some(dir) = &module.directory {
            let dir = assert_inside_modules_dir(&self.modules_dir, dir)?;
            std::fs::remove_dir_all(dir).map_err(CompositionError::IoError)?;
        }

        // Refresh discovered modules
        self.discover_modules()?;

        Ok(())
    }

    /// List all installed modules
    pub fn list_modules(&self) -> Vec<ModuleInfo> {
        self.discovered.clone()
    }

    /// Resolve dependencies for a set of modules using the cached discovery snapshot.
    ///
    /// Call [`discover_modules`](Self::discover_modules) after install/remove so the cache is current.
    pub fn resolve_dependencies(&self, module_names: &[String]) -> Result<Vec<ModuleInfo>> {
        if module_names.is_empty() {
            return Ok(Vec::new());
        }

        if self.discovered_raw.is_empty() {
            return Err(CompositionError::ModuleNotFound(
                "No module discovery cache; call discover_modules() first".to_string(),
            ));
        }

        let requested: Vec<_> = self
            .discovered_raw
            .iter()
            .filter(|d| module_names.contains(&d.manifest.name))
            .cloned()
            .collect();

        let resolution =
            RefModuleDependencies::resolve(&requested).map_err(CompositionError::from)?;

        // Build result with resolved modules
        let mut resolved = Vec::new();
        for name in &resolution.load_order {
            let module = self.get_module(name, None)?;
            resolved.push(module);
        }

        Ok(resolved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(feature = "registry", feature = "git"))]
    use tempfile::TempDir;

    #[test]
    fn module_dir_name_rejects_escape_and_empty() {
        assert!(module_dir_name("../escaped").is_err());
        assert!(module_dir_name("..").is_err());
        assert!(module_dir_name(".").is_err());
        assert!(module_dir_name("").is_err());
        assert!(module_dir_name("foo/bar").is_err());
        assert!(module_dir_name("ok-module").is_ok());
    }

    #[cfg(feature = "git")]
    #[test]
    fn git_trailing_slash_and_dotdot_git_are_rejected() {
        assert_eq!(
            git_module_dir_name("https://github.com/org/repo.git/").unwrap(),
            "repo"
        );
        assert!(git_module_dir_name("https://example.com/..git").is_err());
        assert!(git_module_dir_name("/").is_err());
        assert_eq!(
            git_module_dir_name("https://github.com/org/repo.git").unwrap(),
            "repo"
        );
    }

    #[cfg(any(feature = "registry", feature = "git"))]
    #[test]
    fn escaped_module_name_does_not_leave_modules_dir() {
        let temp = TempDir::new().unwrap();
        let modules = temp.path().join("modules");
        fs::create_dir_all(&modules).unwrap();
        fs::write(modules.join("keep.txt"), b"keep").unwrap();
        let err = contained_module_dir(&modules, "../escaped").unwrap_err();
        assert!(err.to_string().contains("Invalid module directory name"));
        assert!(modules.join("keep.txt").exists());
        assert!(!temp.path().join("escaped").exists());
    }

    #[cfg(feature = "registry")]
    #[test]
    fn registry_http_requires_https_unless_insecure_flag() {
        assert!(url_scheme_allowed("https://registry.example/index.json", false).is_ok());
        assert!(url_scheme_allowed("http://registry.example/index.json", false).is_err());
        assert!(url_scheme_allowed("http://registry.example/index.json", true).is_ok());
        assert!(url_scheme_allowed("file:///tmp/index.json", true).is_err());
    }

    #[cfg(feature = "registry")]
    #[test]
    fn oversized_http_body_fails_before_full_buffer() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let body = vec![b'a'; 64];
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        });

        let client = registry_http_client(true).unwrap();
        let url = format!("http://{addr}/mod.tar.gz");
        let err = fetch_capped(&client, &url, 16, true, "Module archive").unwrap_err();
        assert!(
            err.to_string().contains("too large"),
            "unexpected error: {err}"
        );
    }

    #[cfg(feature = "registry")]
    #[test]
    fn tar_member_larger_than_entry_cap_fails() {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use std::io::Read;
        use tar::{Builder, Header};

        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("mod.tar.gz");
        let dest = temp.path().join("out");
        fs::create_dir_all(&dest).unwrap();

        let gz = GzEncoder::new(
            fs::File::create(&archive_path).unwrap(),
            Compression::fast(),
        );
        let mut builder = Builder::new(gz);
        let mut header = Header::new_gnu();
        header.set_path("huge.bin").unwrap();
        header.set_size(MAX_TAR_ENTRY_BYTES + 1);
        header.set_cksum();
        builder
            .append(&header, std::io::repeat(0).take(MAX_TAR_ENTRY_BYTES + 1))
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();

        let err = extract_tar_gz_safe(&archive_path, &dest).unwrap_err();
        assert!(
            err.to_string().contains("too large"),
            "unexpected error: {err}"
        );
        assert!(modules_dir_untouched_or_empty(&dest));
    }

    #[cfg(feature = "registry")]
    fn modules_dir_untouched_or_empty(dest: &Path) -> bool {
        fs::read_dir(dest)
            .map(|entries| entries.count() == 0)
            .unwrap_or(false)
    }

    #[cfg(feature = "git")]
    #[test]
    fn git_install_trailing_slash_does_not_wipe_modules_dir() {
        let temp = TempDir::new().unwrap();
        let modules = temp.path().join("modules");
        fs::create_dir_all(&modules).unwrap();
        fs::write(modules.join("keep.txt"), b"keep").unwrap();
        let mut registry = ModuleRegistry::new(&modules);
        let _ = registry.install_module(ModuleSource::Git {
            url: "https://127.0.0.1:9/org/repo.git/".into(),
            tag: None,
        });
        assert!(modules.join("keep.txt").exists());
        assert!(modules.is_dir());
    }
}
