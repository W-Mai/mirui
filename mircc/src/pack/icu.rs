//! External `icu` CLI discovery, invocation, and deterministic content-hash cache.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use super::PackError;
use super::manifest::{FontAssetSpec, FramesAssetSpec, ImageAssetSpec};
use super::sha256::Sha256;

const CACHE_SCHEMA_VERSION: &[u8] = b"mircc-pack-cache-v1";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, PackError> {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("mircc-{prefix}-{pid}-{seq}"));
        std::fs::create_dir_all(&path).map_err(|err| PackError::Io {
            path: path.clone(),
            message: err.to_string(),
        })?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(crate) struct IcuRunner {
    explicit_bin: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    offline: bool,
    resolved: Option<(PathBuf, String)>,
    pub(crate) invocations: usize,
    pub(crate) cache_hits: usize,
}

impl IcuRunner {
    pub(crate) fn new(
        explicit_bin: Option<PathBuf>,
        cache_dir: Option<PathBuf>,
        offline: bool,
    ) -> Self {
        Self {
            explicit_bin,
            cache_dir,
            offline,
            resolved: None,
            invocations: 0,
            cache_hits: 0,
        }
    }

    fn resolve_icu(&mut self) -> Result<(PathBuf, String), PackError> {
        if let Some((bin, ver)) = &self.resolved {
            return Ok((bin.clone(), ver.clone()));
        }

        let candidate = if let Some(path) = &self.explicit_bin {
            path.clone()
        } else if let Ok(env_path) = std::env::var("MIRCC_ICU")
            && !env_path.is_empty()
        {
            PathBuf::from(env_path)
        } else {
            find_in_path("icu").ok_or(PackError::MissingIcu)?
        };

        let output = Command::new(&candidate)
            .arg("--version")
            .output()
            .map_err(|err| {
                if err.kind() == std::io::ErrorKind::NotFound {
                    PackError::MissingIcu
                } else {
                    PackError::IcuFailed {
                        asset: String::from("<version probe>"),
                        command: format!("{} --version", candidate.display()),
                        exit_code: None,
                        stderr: err.to_string(),
                    }
                }
            })?;

        if !output.status.success() {
            return Err(PackError::IcuFailed {
                asset: String::from("<version probe>"),
                command: format!("{} --version", candidate.display()),
                exit_code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }

        let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
        self.resolved = Some((candidate.clone(), version.clone()));
        Ok((candidate, version))
    }

    pub(crate) fn convert_image(
        &mut self,
        name: &str,
        src_path: &Path,
        spec: &ImageAssetSpec,
        default_format: Option<&str>,
    ) -> Result<Vec<u8>, PackError> {
        let src_bytes = std::fs::read(src_path).map_err(|err| PackError::Io {
            path: src_path.to_path_buf(),
            message: err.to_string(),
        })?;
        let (bin, version) = self.resolve_icu()?;

        let effective_format = spec.format.as_deref().or(default_format);
        let mut hasher = Sha256::new();
        hasher.update_field(b"schema", CACHE_SCHEMA_VERSION);
        hasher.update_field(b"kind", b"image");
        hasher.update_field(b"icu_version", version.as_bytes());
        hasher.update_field(b"src_bytes", &src_bytes);
        hasher.update_field(b"format", effective_format.unwrap_or("").as_bytes());
        hasher.update_field(
            b"coding",
            spec.coding.as_deref().unwrap_or("raw").as_bytes(),
        );
        hasher.update_field(
            b"quality",
            &spec
                .quality
                .map(|v| v.to_string())
                .unwrap_or_default()
                .into_bytes(),
        );
        hasher.update_field(
            b"stride_align",
            &spec
                .stride_align
                .map(|v| v.to_string())
                .unwrap_or_default()
                .into_bytes(),
        );
        hasher.update_field(
            b"dither",
            &spec
                .dither
                .map(|v| v.to_string())
                .unwrap_or_default()
                .into_bytes(),
        );
        let cache_key = hasher.finalize_hex();

        if let Some(cached) = self.read_cache(&cache_key)? {
            self.cache_hits += 1;
            return Ok(cached);
        }
        if self.offline {
            return Err(PackError::OfflineCacheMiss {
                asset: name.to_string(),
            });
        }

        let tmp = TempDirGuard::new("icu-img")?;
        let mut cmd = Command::new(&bin);
        cmd.arg("convert")
            .arg(src_path)
            .arg("-F")
            .arg("mirx")
            .arg("-O")
            .arg(tmp.path())
            .arg("-r");
        if let Some(fmt) = effective_format {
            cmd.arg("--output-color-format").arg(fmt);
        }
        if let Some(coding) = &spec.coding {
            cmd.arg("--mirx-coding").arg(coding);
        }
        if let Some(quality) = spec.quality {
            cmd.arg("--mirx-quality").arg(quality.to_string());
        }
        if let Some(align) = spec.stride_align {
            cmd.arg("--output-stride-align").arg(align.to_string());
        }
        if let Some(dither) = spec.dither {
            cmd.arg("--dither").arg(dither.to_string());
        }

        let bytes = self.run_and_collect_single_mirx(name, &mut cmd, tmp.path())?;
        self.write_cache(&cache_key, &bytes)?;
        Ok(bytes)
    }

    pub(crate) fn convert_vector(
        &mut self,
        name: &str,
        src_path: &Path,
    ) -> Result<Vec<u8>, PackError> {
        let src_bytes = std::fs::read(src_path).map_err(|err| PackError::Io {
            path: src_path.to_path_buf(),
            message: err.to_string(),
        })?;
        let (bin, version) = self.resolve_icu()?;

        let mut hasher = Sha256::new();
        hasher.update_field(b"schema", CACHE_SCHEMA_VERSION);
        hasher.update_field(b"kind", b"vector");
        hasher.update_field(b"icu_version", version.as_bytes());
        hasher.update_field(b"src_bytes", &src_bytes);
        let cache_key = hasher.finalize_hex();

        if let Some(cached) = self.read_cache(&cache_key)? {
            self.cache_hits += 1;
            return Ok(cached);
        }
        if self.offline {
            return Err(PackError::OfflineCacheMiss {
                asset: name.to_string(),
            });
        }

        let tmp = TempDirGuard::new("icu-vec")?;
        let mut cmd = Command::new(&bin);
        cmd.arg("convert")
            .arg(src_path)
            .arg("-F")
            .arg("mirx")
            .arg("-O")
            .arg(tmp.path())
            .arg("-r");

        let bytes = self.run_and_collect_single_mirx(name, &mut cmd, tmp.path())?;
        self.write_cache(&cache_key, &bytes)?;
        Ok(bytes)
    }

    pub(crate) fn encode_frames(
        &mut self,
        name: &str,
        src_path: &Path,
        spec: &FramesAssetSpec,
        limits: &mirx::reader::PayloadLimits,
        default_format: Option<&str>,
    ) -> Result<Vec<u8>, PackError> {
        let src_bytes = std::fs::read(src_path).map_err(|err| PackError::Io {
            path: src_path.to_path_buf(),
            message: err.to_string(),
        })?;
        let (bin, version) = self.resolve_icu()?;
        let mut options = spec.options();
        if options[0].1.is_none() {
            options[0].1 = default_format.map(str::to_string);
        }
        let mut hasher = Sha256::new();
        hasher.update_field(b"schema", CACHE_SCHEMA_VERSION);
        hasher.update_field(b"kind", b"frames");
        hasher.update_field(b"icu_version", version.as_bytes());
        hasher.update_field(b"src_bytes", &src_bytes);
        for (flag, value) in &options {
            if let Some(value) = value {
                hasher.update_field(flag.as_bytes(), value.as_bytes());
            }
        }
        let key = hasher.finalize_hex();
        if let Some(cached) = self.read_cache(&key)? {
            self.cache_hits += 1;
            return Ok(cached);
        }
        if self.offline {
            return Err(PackError::OfflineCacheMiss {
                asset: name.to_string(),
            });
        }

        let tmp = TempDirGuard::new("icu-frames")?;
        let mut cmd = Command::new(bin);
        cmd.arg("encode-frames")
            .arg(src_path)
            .arg("-O")
            .arg(tmp.path().join("out.mirx"))
            .arg("-r");
        for (flag, value) in options {
            if let Some(value) = value {
                cmd.arg(flag).arg(value);
            }
        }
        let bytes = self.run_and_collect_single_mirx(name, &mut cmd, tmp.path())?;
        super::open_bundle_frames(name, &bytes, limits)?;
        self.write_cache(&key, &bytes)?;
        Ok(bytes)
    }

    pub(crate) fn bake_font(
        &mut self,
        name: &str,
        src_path: &Path,
        spec: &FontAssetSpec,
        resolved_charset: &str,
    ) -> Result<Vec<u8>, PackError> {
        let src_bytes = std::fs::read(src_path).map_err(|err| PackError::Io {
            path: src_path.to_path_buf(),
            message: err.to_string(),
        })?;
        let (bin, version) = self.resolve_icu()?;

        let format = spec.format.as_deref().unwrap_or("sdf");
        let bit_depth = spec.bit_depth.unwrap_or(8);

        let mut hasher = Sha256::new();
        hasher.update_field(b"schema", CACHE_SCHEMA_VERSION);
        hasher.update_field(b"kind", b"font");
        hasher.update_field(b"icu_version", version.as_bytes());
        hasher.update_field(b"src_bytes", &src_bytes);
        hasher.update_field(b"size", &spec.size.to_le_bytes());
        hasher.update_field(b"format", format.as_bytes());
        hasher.update_field(b"bit_depth", &[bit_depth]);
        hasher.update_field(
            b"spread",
            &spec
                .spread
                .map(|v| v.to_string())
                .unwrap_or_default()
                .into_bytes(),
        );
        hasher.update_field(
            b"min_ppem",
            &spec
                .min_ppem
                .map(|v| v.to_string())
                .unwrap_or_default()
                .into_bytes(),
        );
        hasher.update_field(
            b"max_ppem",
            &spec
                .max_ppem
                .map(|v| v.to_string())
                .unwrap_or_default()
                .into_bytes(),
        );
        hasher.update_field(b"charset", resolved_charset.as_bytes());
        let cache_key = hasher.finalize_hex();

        if let Some(cached) = self.read_cache(&cache_key)? {
            self.cache_hits += 1;
            return Ok(cached);
        }
        if self.offline {
            return Err(PackError::OfflineCacheMiss {
                asset: name.to_string(),
            });
        }

        let tmp = TempDirGuard::new("icu-font")?;
        let charset_path = tmp.path().join("charset.txt");
        std::fs::write(&charset_path, resolved_charset.as_bytes()).map_err(|err| {
            PackError::Io {
                path: charset_path.clone(),
                message: err.to_string(),
            }
        })?;

        let out_dir = tmp.path().join("out");
        std::fs::create_dir_all(&out_dir).map_err(|err| PackError::Io {
            path: out_dir.clone(),
            message: err.to_string(),
        })?;

        let mut cmd = Command::new(&bin);
        cmd.arg("bake-font")
            .arg(src_path)
            .arg("--charset-file")
            .arg(&charset_path)
            .arg("--size")
            .arg(spec.size.to_string())
            .arg("--format")
            .arg(format)
            .arg("--bit-depth")
            .arg(bit_depth.to_string())
            .arg("-O")
            .arg(&out_dir)
            .arg("-r");
        if let Some(spread) = spec.spread {
            cmd.arg("--spread").arg(spread.to_string());
        }
        if let Some(min_ppem) = spec.min_ppem {
            cmd.arg("--min-ppem").arg(min_ppem.to_string());
        }
        if let Some(max_ppem) = spec.max_ppem {
            cmd.arg("--max-ppem").arg(max_ppem.to_string());
        }

        let bytes = self.run_and_collect_single_mirx(name, &mut cmd, &out_dir)?;
        self.write_cache(&cache_key, &bytes)?;
        Ok(bytes)
    }

    fn run_and_collect_single_mirx(
        &mut self,
        asset: &str,
        cmd: &mut Command,
        out_dir: &Path,
    ) -> Result<Vec<u8>, PackError> {
        self.invocations += 1;
        let cmd_desc = format!("{cmd:?}");
        let output = cmd.output().map_err(|err| PackError::IcuFailed {
            asset: asset.to_string(),
            command: cmd_desc.clone(),
            exit_code: None,
            stderr: err.to_string(),
        })?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            return Err(PackError::IcuFailed {
                asset: asset.to_string(),
                command: cmd_desc,
                exit_code: output.status.code(),
                stderr,
            });
        }

        let mut mirx_files: Vec<PathBuf> = Vec::new();
        collect_mirx_files(out_dir, &mut mirx_files)?;
        mirx_files.sort();

        match mirx_files.as_slice() {
            [only] => std::fs::read(only).map_err(|err| PackError::Io {
                path: only.clone(),
                message: err.to_string(),
            }),
            [] => Err(PackError::IcuFailed {
                asset: asset.to_string(),
                command: cmd_desc,
                exit_code: output.status.code(),
                stderr: if stderr.is_empty() {
                    String::from("`icu` exited 0 without producing a .mirx output file")
                } else {
                    stderr
                },
            }),
            many => Err(PackError::IcuFailed {
                asset: asset.to_string(),
                command: cmd_desc,
                exit_code: output.status.code(),
                stderr: format!(
                    "`icu` produced {} .mirx files instead of 1: {:?}",
                    many.len(),
                    many
                ),
            }),
        }
    }

    fn read_cache(&self, key: &str) -> Result<Option<Vec<u8>>, PackError> {
        let Some(dir) = &self.cache_dir else {
            return Ok(None);
        };
        let path = dir.join(format!("{key}.mirx"));
        if !path.is_file() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path).map_err(|err| PackError::Io {
            path,
            message: err.to_string(),
        })?;
        Ok(Some(bytes))
    }

    fn write_cache(&self, key: &str, bytes: &[u8]) -> Result<(), PackError> {
        let Some(dir) = &self.cache_dir else {
            return Ok(());
        };
        std::fs::create_dir_all(dir).map_err(|err| PackError::Io {
            path: dir.clone(),
            message: err.to_string(),
        })?;
        let final_path = dir.join(format!("{key}.mirx"));
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = dir.join(format!(".{key}.{}.{seq}.tmp", std::process::id()));
        std::fs::write(&tmp_path, bytes).map_err(|err| PackError::Io {
            path: tmp_path.clone(),
            message: err.to_string(),
        })?;
        if let Err(err) = std::fs::rename(&tmp_path, &final_path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(PackError::Io {
                path: final_path,
                message: err.to_string(),
            });
        }
        Ok(())
    }
}

fn collect_mirx_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), PackError> {
    let entries = std::fs::read_dir(dir).map_err(|err| PackError::Io {
        path: dir.to_path_buf(),
        message: err.to_string(),
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| PackError::Io {
            path: dir.to_path_buf(),
            message: err.to_string(),
        })?;
        let path = entry.path();
        if path.is_dir() {
            collect_mirx_files(&path, out)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mirx"))
        {
            out.push(path);
        }
    }
    Ok(())
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(&exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
