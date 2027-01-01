use std::collections::BTreeMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::Command;

use mirui_bench::{
    ALL_BENCHMARKS, BenchCategory, BenchFontMode, BenchProfile, BenchReport, DirtySummary,
    MemorySummary, PhaseBreakdown, RunConfig, SCORE_VERSION, ScoreCard, ScorePillar, SwQuality,
    ThroughputMetric, TimingSummary, find_spec, run_benchmark, run_suite,
};
use serde_json::{Map, Value, json};

use super::{Result, bench_assets};

const SCHEMA_VERSION: u32 = 1;

pub fn run(args: &[String]) -> Result {
    let root = PathBuf::from(super::project_root());
    match args.first().map(String::as_str) {
        Some("gen-assets") => bench_assets::generate_assets(&root),
        Some("export-assets") => export_assets(&root, &args[1..]),
        Some("import") => import_profile(&root, &args[1..]),
        Some("patch-footprint") => patch_footprint(&root, &args[1..]),
        Some("verify") => verify_all(&root),
        Some("quality-ab") => export_quality_ab(&root),
        _ => Err(
            "usage: cargo xtask bench <gen-assets|export-assets|import|patch-footprint|verify|quality-ab>"
                .into(),
        ),
    }
}

/// Extract `// @bench-snippet:start <id>` .. `// @bench-snippet:end` markers from `mirui-bench/src`.
fn extract_snippets(root: &Path) -> Result<BTreeMap<String, (String, String)>> {
    let src_dir = root.join("benchmarks/mirui-bench/src");
    let mut map = BTreeMap::new();
    let mut stack = vec![src_dir.clone()];

    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|s| s.to_str()) != Some("rs") {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let text = fs::read_to_string(&path)?;
            let mut active_id: Option<String> = None;
            let mut lines: Vec<&str> = Vec::new();
            for line in text.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("// @bench-snippet:start ") {
                    active_id = Some(rest.trim().to_string());
                    lines.clear();
                } else if trimmed == "// @bench-snippet:end" {
                    if let Some(id) = active_id.take() {
                        let dedented = dedent_lines(&lines);
                        map.insert(id, (rel.clone(), dedented));
                    }
                    lines.clear();
                } else if active_id.is_some() {
                    lines.push(line);
                }
            }
        }
    }
    Ok(map)
}

fn dedent_lines(lines: &[&str]) -> String {
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| {
            if l.len() >= min_indent {
                &l[min_indent..]
            } else {
                l.trim_start()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn scorecard_to_json(card: &ScoreCard) -> Value {
    let pillars: Vec<Value> = card
        .pillars
        .iter()
        .map(|p| {
            json!({
                "id": p.pillar.as_str(),
                "labelEn": p.pillar.label_en(),
                "labelZh": p.pillar.label_zh(),
                "weight": p.weight,
                "score": p.score,
                "stability": p.stability,
                "itemCount": p.item_count,
            })
        })
        .collect();
    let items: Vec<Value> = card
        .items
        .iter()
        .map(|it| {
            json!({
                "id": it.id,
                "pillar": it.pillar.as_str(),
                "score": it.score,
                "stability": it.stability,
                "effectiveUs": (it.effective_us * 100.0).round() / 100.0,
                "refUs": it.ref_us,
            })
        })
        .collect();
    json!({
        "version": SCORE_VERSION,
        "tier": card.profile.as_str(),
        "totalScore": card.total_score,
        "stability": card.stability,
        "pillars": pillars,
        "items": items,
    })
}

fn report_to_json(report: &BenchReport) -> Result<Value> {
    let s = report.to_json_string();
    Ok(serde_json::from_str(&s)?)
}

/// Encode an RGBA8888 framebuffer as a lossless high-compression PNG (dropping a constant
/// opaque alpha channel to 24-bit RGB to cut repository and web-load size by ~20×).
fn save_compressed_png(path: &Path, width: u16, height: u16, rgba8888: &[u8]) -> Result {
    let file = fs::File::create(path)?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, u32::from(width), u32::from(height));
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);

    let all_opaque = rgba8888.chunks_exact(4).all(|px| px[3] == 255);
    if all_opaque {
        encoder.set_color(png::ColorType::Rgb);
        let mut rgb = Vec::with_capacity((rgba8888.len() / 4) * 3);
        for px in rgba8888.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
        }
        let mut png_writer = encoder.write_header()?;
        png_writer.write_image_data(&rgb)?;
    } else {
        encoder.set_color(png::ColorType::Rgba);
        let mut png_writer = encoder.write_header()?;
        png_writer.write_image_data(rgba8888)?;
    }
    Ok(())
}

/// Collect authoritative `no_std` golden FNV-64 framebuffer hashes by running
/// `mirui-bench`'s host `nostd_golden` helper (`quad-aa` 2×2 for Standard, or
/// `--crisp` without `quad-aa` for Embedded Crisp).
fn collect_nostd_golden_hashes(
    root: &Path,
    crisp: bool,
    quad_aa: bool,
    band_height: Option<u16>,
) -> Result<BTreeMap<(String, String), String>> {
    let label = match (crisp, quad_aa, band_height) {
        (false, true, None) => "no_std + quad-aa (Standard)",
        (true, false, None) => "no_std + Crisp (quad-aa OFF)",
        (true, true, None) => "no_std + Crisp (quad-aa ON)",
        (false, false, None) => "no_std + Standard (quad-aa OFF)",
        (false, true, Some(_)) => "no_std + quad-aa Band (Standard)",
        (true, false, Some(_)) => "no_std + Crisp Band (quad-aa OFF)",
        (true, true, Some(_)) => "no_std + Crisp Band (quad-aa ON)",
        (false, false, Some(_)) => "no_std + Standard Band (quad-aa OFF)",
    };
    println!("==> Collecting host {label} golden hashes ...");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let features = if quad_aa { "quad-aa,mirvm" } else { "mirvm" };
    let mut cmd = Command::new(cargo);
    cmd.current_dir(root).args([
        "run",
        "--release",
        "-p",
        "mirui-bench",
        "--no-default-features",
        "--features",
        features,
        "--example",
        "nostd_golden",
    ]);
    let mut extra: Vec<String> = Vec::new();
    if crisp {
        extra.push("--crisp".to_string());
    }
    if let Some(lines) = band_height {
        extra.push("--band".to_string());
        extra.push(lines.to_string());
    }
    if !extra.is_empty() {
        cmd.arg("--");
        cmd.args(&extra);
    }
    let output = cmd.output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("nostd_golden ({label}) failed: {stderr}").into());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut map = BTreeMap::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.trim().split('\t').collect();
        if parts.len() == 3 {
            map.insert(
                (parts[1].to_string(), parts[0].to_string()),
                parts[2].to_string(),
            );
        }
    }
    if map.is_empty() {
        return Err(format!("nostd_golden ({label}) produced no hashes").into());
    }
    Ok(map)
}

#[derive(Clone, Copy, Debug, Default)]
struct ElfFootprint {
    flash_bytes: u64,
    fast_code_ram_bytes: u64,
    static_data_ram_bytes: u64,
    stack_headroom_bytes: u64,
}

/// Zero-dependency pure-Rust ELF32 little-endian section reader (supports Xtensa, RISC-V,
/// and ARM Cortex-M firmware binaries without needing external `size` / `objdump` tools).
fn parse_elf32_footprint(path: &Path, heap_arena_bytes: u64) -> Result<ElfFootprint> {
    let bytes =
        fs::read(path).map_err(|e| format!("failed to read ELF `{}`: {e}", path.display()))?;
    if bytes.len() < 52 || &bytes[0..4] != b"\x7fELF" || bytes[4] != 1 || bytes[5] != 1 {
        return Err(format!("`{}` is not a little-endian ELF32 image", path.display()).into());
    }
    let read_u16 = |off: usize| -> u16 { u16::from_le_bytes([bytes[off], bytes[off + 1]]) };
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    };

    let e_shoff = read_u32(32) as usize;
    let e_shentsize = read_u16(46) as usize;
    let e_shnum = read_u16(48) as usize;
    let e_shstrndx = read_u16(50) as usize;
    if e_shoff == 0 || e_shentsize < 40 || e_shstrndx >= e_shnum {
        return Err(format!("invalid ELF section header table in `{}`", path.display()).into());
    }
    let shstr_hdr = e_shoff + e_shstrndx * e_shentsize;
    if shstr_hdr + 24 > bytes.len() {
        return Err("truncated ELF .shstrtab header".into());
    }
    let shstr_off = read_u32(shstr_hdr + 16) as usize;
    let shstr_len = read_u32(shstr_hdr + 20) as usize;
    if shstr_off + shstr_len > bytes.len() {
        return Err("truncated ELF .shstrtab payload".into());
    }
    let shstr = &bytes[shstr_off..shstr_off + shstr_len];

    let mut fp = ElfFootprint::default();
    for idx in 0..e_shnum {
        let off = e_shoff + idx * e_shentsize;
        if off + 24 > bytes.len() {
            break;
        }
        let sh_name = read_u32(off) as usize;
        let sh_type = read_u32(off + 4);
        let sh_flags = read_u32(off + 8);
        let sh_size = u64::from(read_u32(off + 20));
        // Only SHF_ALLOC (0x2) sections with non-zero size occupy Flash or RAM.
        if (sh_flags & 0x2) == 0 || sh_size == 0 || sh_name >= shstr.len() {
            continue;
        }
        let end = shstr[sh_name..]
            .iter()
            .position(|&b| b == 0)
            .map(|p| sh_name + p)
            .unwrap_or(shstr.len());
        let name = String::from_utf8_lossy(&shstr[sh_name..end]);

        // Skip esp-hal linker alignment mirror spacers (`*_dummy`).
        if name.ends_with("_dummy") {
            continue;
        }
        if name == ".stack" || name.starts_with(".stack.") {
            fp.stack_headroom_bytes = fp.stack_headroom_bytes.saturating_add(sh_size);
            continue;
        }
        if name.starts_with(".rwtext")
            || name.starts_with(".iram")
            || name.starts_with(".itcm")
            || name.starts_with(".ramfunc")
            || name == ".vectors"
            || name == ".trap"
            || name.starts_with(".trap.")
        {
            fp.fast_code_ram_bytes = fp.fast_code_ram_bytes.saturating_add(sh_size);
            continue;
        }
        if name.starts_with(".flash.")
            || name.starts_with(".rodata")
            || name == ".text"
            || name.starts_with(".text.")
            || name == ".isr_vector"
        {
            // SHT_PROGBITS (1) occupies Flash image storage.
            if sh_type == 1 {
                fp.flash_bytes = fp.flash_bytes.saturating_add(sh_size);
            }
            continue;
        }
        if name.starts_with(".data")
            || name.starts_with(".bss")
            || name.starts_with(".dram")
            || name.starts_with(".dtcm")
            || name.starts_with(".sdata")
            || name.starts_with(".sbss")
            || name.starts_with(".noinit")
            || name.starts_with(".uninit")
        {
            fp.static_data_ram_bytes = fp.static_data_ram_bytes.saturating_add(sh_size);
        }
    }

    // Subtract reserved static heap arenas (e.g. `esp_alloc::heap_allocator!`) from static data
    // so `staticDataRamBytes + peakInternalHeapBytes` never double-counts the heap pool.
    fp.static_data_ram_bytes = fp.static_data_ram_bytes.saturating_sub(heap_arena_bytes);
    Ok(fp)
}

#[derive(Default)]
struct FootprintOpts {
    elf_path: Option<String>,
    heap_arena_bytes: u64,
    flash_limit_bytes: Option<u64>,
    internal_ram_limit_bytes: Option<u64>,
    external_ram_limit_bytes: Option<u64>,
    fast_code_ram_label: Option<String>,
    static_data_ram_label: Option<String>,
    external_ram_label: Option<String>,
    fb_location: Option<String>,
    band_height: Option<u16>,
}

fn summarize_runtime_memory(reports: &[BenchReport]) -> Option<(u64, u64, u64, u64, f64)> {
    let mut any = false;
    let mut peak_internal = 0u64;
    let mut peak_external = 0u64;
    let mut comp_internal = 0u64;
    let mut comp_external = 0u64;
    let mut max_steady_allocs = 0.0f64;
    for r in reports {
        if let Some(m) = r.memory {
            any = true;
            peak_internal = peak_internal.max(m.peak_internal_bytes);
            peak_external = peak_external.max(m.peak_external_bytes);
            if r.category == BenchCategory::Composite {
                comp_internal = comp_internal.max(m.peak_internal_bytes);
                comp_external = comp_external.max(m.peak_external_bytes);
            }
            if r.category != BenchCategory::Diagnostics {
                max_steady_allocs = max_steady_allocs.max(m.steady_allocs_per_frame);
            }
        }
    }
    any.then_some((
        peak_internal,
        peak_external,
        comp_internal,
        comp_external,
        (max_steady_allocs * 1000.0).round() / 1000.0,
    ))
}

fn build_footprint_json(
    tier: BenchProfile,
    reports: &[BenchReport],
    opts: &FootprintOpts,
) -> Result<Option<Value>> {
    let elf = match opts.elf_path.as_deref() {
        Some(p) if !p.is_empty() => {
            Some(parse_elf32_footprint(Path::new(p), opts.heap_arena_bytes)?)
        }
        _ => None,
    };
    let runtime = summarize_runtime_memory(reports);
    if elf.is_none() && runtime.is_none() {
        return Ok(None);
    }

    let fb_height = opts
        .band_height
        .map(|h| h.max(1).min(tier.height()))
        .unwrap_or_else(|| tier.height());
    let fb_bytes =
        u64::from(tier.width()) * u64::from(fb_height) * (tier.format().bytes_per_pixel() as u64);
    let mut obj = Map::new();
    obj.insert("framebufferBytes".into(), json!(fb_bytes));
    if let Some(ref loc) = opts.fb_location {
        obj.insert("framebufferLocation".into(), json!(loc));
    }
    if let Some(e) = elf {
        if e.flash_bytes > 0 {
            obj.insert("flashBytes".into(), json!(e.flash_bytes));
        }
        if let Some(lim) = opts.flash_limit_bytes {
            obj.insert("flashLimitBytes".into(), json!(lim));
        }
        if e.fast_code_ram_bytes > 0 {
            obj.insert("fastCodeRamBytes".into(), json!(e.fast_code_ram_bytes));
            obj.insert(
                "fastCodeRamLabel".into(),
                json!(opts.fast_code_ram_label.as_deref().unwrap_or("IRAM")),
            );
        }
        obj.insert("staticDataRamBytes".into(), json!(e.static_data_ram_bytes));
        obj.insert(
            "staticDataRamLabel".into(),
            json!(opts.static_data_ram_label.as_deref().unwrap_or("SRAM")),
        );
        if e.stack_headroom_bytes > 0 {
            obj.insert("stackHeadroomBytes".into(), json!(e.stack_headroom_bytes));
        }
    } else if let Some(ref lbl) = opts.static_data_ram_label {
        obj.insert("staticDataRamLabel".into(), json!(lbl));
    }
    if let Some(lim) = opts.internal_ram_limit_bytes {
        obj.insert("internalRamLimitBytes".into(), json!(lim));
    }
    if let Some(lim) = opts.external_ram_limit_bytes {
        obj.insert("externalRamLimitBytes".into(), json!(lim));
    }
    if let Some(ref lbl) = opts.external_ram_label {
        obj.insert("externalRamLabel".into(), json!(lbl));
    }
    if let Some((peak_in, peak_ext, comp_in, comp_ext, max_allocs)) = runtime {
        obj.insert("peakInternalHeapBytes".into(), json!(peak_in));
        obj.insert("peakExternalHeapBytes".into(), json!(peak_ext));
        obj.insert("compositePeakInternalHeapBytes".into(), json!(comp_in));
        obj.insert("compositePeakExternalHeapBytes".into(), json!(comp_ext));
        obj.insert("maxSteadyAllocsPerFrame".into(), json!(max_allocs));
    }
    Ok(Some(Value::Object(obj)))
}

const GOLDEN_HASH_KEYS: &[&str] = &[
    "goldenFbHash",
    "goldenFbHashNoStd",
    "goldenFbHashCrisp",
    "goldenFbHashCrispNoQuadAa",
    "goldenFbHashBand",
    "goldenFbHashBandCrisp",
];

fn extract_hash_fields(obj: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for &key in GOLDEN_HASH_KEYS {
        if let Some(val) = obj.get(key).and_then(Value::as_str) {
            out.insert(key.to_string(), Value::String(val.to_string()));
        }
    }
    out
}

struct ExistingTierHashes {
    current: Map<String, Value>,
    by_version: Map<String, Value>,
}

struct ExistingVersionedHashes {
    prev_version: Option<String>,
    by_tier: BTreeMap<(String, String), ExistingTierHashes>,
}

/// Snapshot any prior-version golden hashes from an existing `scenes.json` so historical
/// real-silicon profiles (captured on earlier `miruiVersion` releases) continue verifying
/// bit-for-bit after rasterization improvements update the current golden set.
fn load_existing_versioned_hashes(scenes_path: &Path) -> ExistingVersionedHashes {
    let empty = ExistingVersionedHashes {
        prev_version: None,
        by_tier: BTreeMap::new(),
    };
    let Ok(raw) = fs::read_to_string(scenes_path) else {
        return empty;
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return empty;
    };
    let prev_version = doc
        .get("miruiVersion")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let mut by_tier = BTreeMap::new();
    let Some(benches) = doc.get("benchmarks").and_then(Value::as_array) else {
        return ExistingVersionedHashes {
            prev_version,
            by_tier,
        };
    };
    for b in benches {
        let Some(id) = b.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(tiers) = b.get("tiers").and_then(Value::as_object) else {
            continue;
        };
        for (tier_name, tval) in tiers {
            let Some(tobj) = tval.as_object() else {
                continue;
            };
            let current = extract_hash_fields(tobj);
            let by_version = tobj
                .get("byVersion")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if !current.is_empty() || !by_version.is_empty() {
                by_tier.insert(
                    (id.to_string(), tier_name.clone()),
                    ExistingTierHashes {
                        current,
                        by_version,
                    },
                );
            }
        }
    }
    ExistingVersionedHashes {
        prev_version,
        by_tier,
    }
}

fn export_assets(root: &Path, args: &[String]) -> Result {
    let mut mirui_version = env!("CARGO_PKG_VERSION").to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mirui-version" => {
                i += 1;
                mirui_version = args
                    .get(i)
                    .cloned()
                    .ok_or("missing value for `--mirui-version`")?;
            }
            other => return Err(format!("unknown export-assets option `{other}`").into()),
        }
        i += 1;
    }

    let snippets = extract_snippets(root)?;
    let nostd_golden = collect_nostd_golden_hashes(root, false, true, None)?;
    let nostd_crisp_no_quad_aa = collect_nostd_golden_hashes(root, true, false, None)?;
    let nostd_band_golden = collect_nostd_golden_hashes(root, false, true, Some(40))?;
    let nostd_band_crisp = collect_nostd_golden_hashes(root, true, false, Some(40))?;
    let public_root = root.join("docs/public/benchmarks");
    let crisp_public_root = public_root.join("crisp");
    let data_root = root.join("docs/data/benchmarks");
    let existing_hashes = load_existing_versioned_hashes(&data_root.join("scenes.json"));
    fs::create_dir_all(&public_root)?;
    fs::create_dir_all(&crisp_public_root)?;
    fs::create_dir_all(&data_root)?;

    crate::HOST_ALLOC.set_enabled(true);
    let mut per_tier_reports: BTreeMap<&'static str, Vec<BenchReport>> = BTreeMap::new();
    let mut per_tier_crisp_reports: BTreeMap<&'static str, Vec<BenchReport>> = BTreeMap::new();
    // bench_id -> tier -> metadata JSON
    let mut golden_by_bench: BTreeMap<String, Map<String, Value>> = BTreeMap::new();

    for profile in BenchProfile::ALL {
        let tier_slug = profile.as_str();
        let tier_dir = public_root.join(tier_slug);
        let crisp_tier_dir = crisp_public_root.join(tier_slug);
        fs::create_dir_all(&tier_dir)?;
        fs::create_dir_all(&crisp_tier_dir)?;

        println!(
            "==> Running mirui-bench Standard suite on {} ...",
            profile.label()
        );
        let out = run_suite(
            RunConfig::for_profile(profile).with_memory_profiler(Some(&crate::HOST_ALLOC)),
            true,
            None,
            None,
            |report| {
                let mem_str = report
                    .memory
                    .map(|m| {
                        format!(
                            "heap={:6.1}KiB alloc={:.2}/f",
                            (m.peak_total_bytes as f64) / 1024.0,
                            m.steady_allocs_per_frame
                        )
                    })
                    .unwrap_or_default();
                println!(
                    "  [{:<8}] {:<26} avg={:8.1}µs  {:>8.1} {:<12} {} hash={:016x}",
                    tier_slug,
                    report.id,
                    report.timing.avg_us(),
                    report.throughput.value,
                    report.throughput.unit,
                    mem_str,
                    report.fb_hash
                );
            },
        );
        println!(
            "  => {} Standard mirui Score v1 = {} (Stability {}/100)",
            profile.label(),
            out.scorecard.total_score,
            out.scorecard.stability
        );

        let mut png_paths: BTreeMap<&'static str, String> = BTreeMap::new();
        for (id, snap) in &out.snapshots {
            let png_file = tier_dir.join(format!("{id}.png"));
            save_compressed_png(&png_file, snap.width, snap.height, &snap.rgba8888)?;
            png_paths.insert(*id, format!("/benchmarks/{tier_slug}/{id}.png"));
        }

        println!(
            "==> Running mirui-bench Embedded Crisp suite on {} ...",
            profile.label()
        );
        let crisp_cfg = RunConfig::for_profile(profile)
            .with_quality(SwQuality::CRISP)
            .with_font_mode(BenchFontMode::MultiStrikeA4)
            .with_memory_profiler(Some(&crate::HOST_ALLOC));
        let crisp_out = run_suite(crisp_cfg, true, None, None, |report| {
            let mem_str = report
                .memory
                .map(|m| {
                    format!(
                        "heap={:6.1}KiB alloc={:.2}/f",
                        (m.peak_total_bytes as f64) / 1024.0,
                        m.steady_allocs_per_frame
                    )
                })
                .unwrap_or_default();
            println!(
                "  [{:<8}:crisp] {:<26} avg={:8.1}µs  {:>8.1} {:<12} {} hash={:016x}",
                tier_slug,
                report.id,
                report.timing.avg_us(),
                report.throughput.value,
                report.throughput.unit,
                mem_str,
                report.fb_hash
            );
        });
        println!(
            "  => {} Crisp mirui Score v1 = {} (Stability {}/100)",
            profile.label(),
            crisp_out.scorecard.total_score,
            crisp_out.scorecard.stability
        );

        let mut crisp_png_paths: BTreeMap<&'static str, String> = BTreeMap::new();
        for (id, snap) in &crisp_out.snapshots {
            let png_file = crisp_tier_dir.join(format!("{id}.png"));
            save_compressed_png(&png_file, snap.width, snap.height, &snap.rgba8888)?;
            crisp_png_paths.insert(*id, format!("/benchmarks/crisp/{tier_slug}/{id}.png"));
        }
        let crisp_hashes: BTreeMap<&'static str, u64> = crisp_out
            .reports
            .iter()
            .map(|r| (r.id, r.fb_hash))
            .collect();

        for report in &out.reports {
            let entry = golden_by_bench.entry(report.id.to_string()).or_default();
            let mut tier_obj = Map::new();
            if report.fb_hash != 0 {
                tier_obj.insert(
                    "goldenFbHash".into(),
                    Value::String(format!("{:016x}", report.fb_hash)),
                );
                if let Some(ns_hash) =
                    nostd_golden.get(&(report.id.to_string(), tier_slug.to_string()))
                {
                    tier_obj.insert("goldenFbHashNoStd".into(), Value::String(ns_hash.clone()));
                }
                if let Some(&crisp_hash) = crisp_hashes.get(report.id)
                    && crisp_hash != 0
                {
                    tier_obj.insert(
                        "goldenFbHashCrisp".into(),
                        Value::String(format!("{crisp_hash:016x}")),
                    );
                }
                if let Some(crisp_ns_hash) =
                    nostd_crisp_no_quad_aa.get(&(report.id.to_string(), tier_slug.to_string()))
                {
                    tier_obj.insert(
                        "goldenFbHashCrispNoQuadAa".into(),
                        Value::String(crisp_ns_hash.clone()),
                    );
                }
                if let Some(band_hash) =
                    nostd_band_golden.get(&(report.id.to_string(), tier_slug.to_string()))
                    && nostd_golden.get(&(report.id.to_string(), tier_slug.to_string()))
                        != Some(band_hash)
                {
                    tier_obj.insert("goldenFbHashBand".into(), Value::String(band_hash.clone()));
                }
                if let Some(band_crisp_hash) =
                    nostd_band_crisp.get(&(report.id.to_string(), tier_slug.to_string()))
                    && nostd_crisp_no_quad_aa.get(&(report.id.to_string(), tier_slug.to_string()))
                        != Some(band_crisp_hash)
                {
                    tier_obj.insert(
                        "goldenFbHashBandCrisp".into(),
                        Value::String(band_crisp_hash.clone()),
                    );
                }
                if let Some(existing) = existing_hashes
                    .by_tier
                    .get(&(report.id.to_string(), tier_slug.to_string()))
                {
                    let new_hashes = extract_hash_fields(&tier_obj);
                    let mut by_ver = existing.by_version.clone();
                    by_ver.remove(&mirui_version);
                    if let Some(ref prev_ver) = existing_hashes.prev_version
                        && prev_ver != &mirui_version
                        && !existing.current.is_empty()
                        && existing.current != new_hashes
                    {
                        by_ver.insert(prev_ver.clone(), Value::Object(existing.current.clone()));
                    }
                    // Drop any historical entry that matches the new top-level hashes identically.
                    by_ver.retain(|_, v| v.as_object() != Some(&new_hashes));
                    if !by_ver.is_empty() {
                        tier_obj.insert("byVersion".into(), Value::Object(by_ver));
                    }
                }
            }
            if let Some(rel_png) = png_paths.get(report.id) {
                tier_obj.insert("png".into(), Value::String(rel_png.clone()));
            }
            if let Some(rel_crisp_png) = crisp_png_paths.get(report.id) {
                tier_obj.insert("pngCrisp".into(), Value::String(rel_crisp_png.clone()));
            }
            tier_obj.insert(
                "dirtyAvgPx".into(),
                json!((report.dirty.avg_dirty_px * 10.0).round() / 10.0),
            );
            tier_obj.insert("dirtyMaxPx".into(), json!(report.dirty.max_dirty_px));
            tier_obj.insert(
                "dirtyRatio".into(),
                json!((report.dirty.dirty_ratio * 10000.0).round() / 10000.0),
            );
            tier_obj.insert("dirtyRects".into(), json!(report.dirty.sample_rects));
            entry.insert(tier_slug.to_string(), Value::Object(tier_obj));
        }

        per_tier_reports.insert(tier_slug, out.reports);
        per_tier_crisp_reports.insert(tier_slug, crisp_out.reports);
    }

    // Build scenes.json catalog
    let mut tiers_meta = Map::new();
    for p in BenchProfile::ALL {
        tiers_meta.insert(
            p.as_str().into(),
            json!({
                "id": p.as_str(),
                "label": p.label(),
                "width": p.width(),
                "height": p.height(),
                "format": p.format_name(),
                "pixels": p.pixel_count(),
                "warmupFrames": p.default_warmup_frames(),
                "measureFrames": p.default_measure_frames(),
                "phaseFrames": p.default_phase_frames(),
            }),
        );
    }

    let pillars_meta: Vec<Value> = ScorePillar::CORE_PILLARS
        .iter()
        .map(|(pillar, weight)| {
            json!({
                "id": pillar.as_str(),
                "labelEn": pillar.label_en(),
                "labelZh": pillar.label_zh(),
                "weight": weight,
            })
        })
        .collect();

    let mut benchmarks_json = Vec::with_capacity(ALL_BENCHMARKS.len());
    for spec in ALL_BENCHMARKS {
        let (source_file, snippet) = snippets
            .get(spec.id)
            .cloned()
            .unwrap_or_else(|| (String::new(), String::new()));
        let tiers = golden_by_bench
            .remove(spec.id)
            .map(Value::Object)
            .unwrap_or_else(|| json!({}));
        benchmarks_json.push(json!({
            "id": spec.id,
            "titleEn": spec.title_en,
            "titleZh": spec.title_zh,
            "summaryEn": spec.summary_en,
            "summaryZh": spec.summary_zh,
            "category": spec.category.as_str(),
            "pillar": spec.pillar.as_str(),
            "refUs": spec.ref_us,
            "strongPerception": spec.strong_perception,
            "visual": spec.visual,
            "tierGate": spec.tier_gate.as_str(),
            "throughputUnit": spec.throughput_unit,
            "snapshotFrame": spec.snapshot_frame,
            "sourceFile": source_file,
            "snippet": snippet,
            "tiers": tiers,
        }));
    }

    let scenes_doc = json!({
        "schemaVersion": SCHEMA_VERSION,
        "scoreVersion": SCORE_VERSION,
        "miruiVersion": mirui_version,
        "tiers": tiers_meta,
        "pillars": pillars_meta,
        "benchmarks": benchmarks_json,
    });
    let scenes_path = data_root.join("scenes.json");
    fs::write(
        &scenes_path,
        format!("{}\n", serde_json::to_string_pretty(&scenes_doc)?),
    )?;
    println!("Wrote {}", scenes_path.display());

    // Export host software reference profile across all 3 tiers (`host-sw.json`), both Standard and Crisp.
    let mut host_layers = Vec::new();
    for p in BenchProfile::ALL {
        let slug = p.as_str();
        for (is_crisp, src_map) in [(false, &per_tier_reports), (true, &per_tier_crisp_reports)] {
            let reports = src_map.get(slug).expect("tier reports");
            let mut items = Vec::with_capacity(reports.len());
            let mut roundtrip_reports = Vec::with_capacity(reports.len());
            for r in reports {
                let val = report_to_json(r)?;
                roundtrip_reports.push(json_to_report(&val, p)?);
                items.push(val);
            }
            // Compute scorecard from the serialized JSON values so `bench verify` matches bit-for-bit.
            let card = ScoreCard::compute(p, &roundtrip_reports);
            let fp_opts = FootprintOpts {
                static_data_ram_label: Some("Host RAM".to_string()),
                fb_location: Some("RAM".to_string()),
                ..Default::default()
            };
            let memory_footprint = build_footprint_json(p, &roundtrip_reports, &fp_opts)?;
            host_layers.push(json!({
                "id": if is_crisp { format!("host_{slug}_crisp") } else { format!("host_{slug}") },
                "labelEn": if is_crisp {
                    format!("Host SW · {} (Embedded Crisp)", p.label())
                } else {
                    format!("Host SW · {}", p.label())
                },
                "labelZh": if is_crisp {
                    format!("宿主机软件渲染 · {}（精锐实战）", p.label())
                } else {
                    format!("宿主机软件渲染 · {}", p.label())
                },
                "tier": slug,
                "qualityMode": if is_crisp { "crisp" } else { "standard" },
                "quadAaMode": "std-sdf",
                "isPrimary": !is_crisp && p == BenchProfile::Rich,
                "buildFlags": if is_crisp {
                    "release, SwQuality::CRISP, MultiStrikeA4"
                } else if cfg!(debug_assertions) {
                    "dev"
                } else {
                    "release"
                },
                "memoryFootprint": memory_footprint,
                "scorecard": scorecard_to_json(&card),
                "results": items,
            }));
        }
    }
    crate::HOST_ALLOC.set_enabled(false);

    let host_doc = json!({
        "schemaVersion": SCHEMA_VERSION,
        "kind": "device-profile",
        "profileId": "host-sw",
        "family": "host",
        "titleEn": "Host Software Reference",
        "titleZh": "宿主机软件渲染参考基线",
        "chip": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "primaryTier": "rich",
        "miruiVersion": mirui_version,
        "hardware": {
            "arch": std::env::consts::ARCH,
            "os": std::env::consts::OS,
            "renderer": "SwRenderer (CPU reference)",
            "buildProfile": if cfg!(debug_assertions) { "debug" } else { "release" },
        },
        "layers": host_layers,
    });
    let host_path = data_root.join("host-sw.json");
    fs::write(
        &host_path,
        format!("{}\n", serde_json::to_string_pretty(&host_doc)?),
    )?;
    println!("Wrote {}", host_path.display());

    Ok(())
}

fn parse_profile_tier(s: &str) -> Result<BenchProfile> {
    match s {
        "compact" => Ok(BenchProfile::Compact),
        "embedded" => Ok(BenchProfile::Embedded),
        "rich" => Ok(BenchProfile::Rich),
        other => Err(format!("unknown tier `{other}` (expected compact|embedded|rich)").into()),
    }
}

fn json_to_report(val: &Value, expected_tier: BenchProfile) -> Result<BenchReport> {
    let id_str = val
        .get("id")
        .and_then(Value::as_str)
        .ok_or("missing report id")?;
    let spec = find_spec(id_str).ok_or_else(|| format!("unknown benchmark id `{id_str}`"))?;
    let tier_str = val
        .get("tier")
        .and_then(Value::as_str)
        .ok_or("missing report tier")?;
    let tier = parse_profile_tier(tier_str)?;
    if tier != expected_tier {
        return Err(format!(
            "benchmark `{id_str}` reported tier `{tier_str}`, expected `{}`",
            expected_tier.as_str()
        )
        .into());
    }
    let fb_hash_hex = val
        .get("fbHash")
        .and_then(Value::as_str)
        .unwrap_or("0000000000000000");
    let fb_hash = u64::from_str_radix(fb_hash_hex, 16)
        .map_err(|_| format!("invalid fbHash hex `{fb_hash_hex}` for `{id_str}`"))?;

    let t = val.get("timing").ok_or("missing timing object")?;
    let num = |obj: &Value, key: &str| -> Result<f64> {
        let v = obj
            .get(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("missing finite number `{key}` for `{id_str}`"))?;
        if !v.is_finite() {
            return Err(format!("non-finite number `{key}` for `{id_str}`").into());
        }
        Ok(v)
    };
    let timing = TimingSummary {
        sample_count: t.get("samples").and_then(Value::as_u64).unwrap_or(0) as u32,
        avg_ns: num(t, "avgUs")? * 1_000.0,
        p50_ns: num(t, "p50Us")? * 1_000.0,
        p95_ns: num(t, "p95Us")? * 1_000.0,
        p99_ns: num(t, "p99Us")? * 1_000.0,
        min_ns: num(t, "minUs")? * 1_000.0,
        max_ns: num(t, "maxUs")? * 1_000.0,
        jitter_ns: num(t, "jitterUs")? * 1_000.0,
        spike_ratio: num(t, "spikeRatio")?,
        within_60fps_pct: num(t, "within60FpsPct")?,
        within_30fps_pct: num(t, "within30FpsPct")?,
        within_ref_pct: num(t, "withinRefPct")?,
        fps: num(t, "fps")?,
    };

    let p = val.get("phasesUs").cloned().unwrap_or_else(|| json!({}));
    let opt_us = |key: &str| p.get(key).and_then(Value::as_f64).unwrap_or(0.0) * 1_000.0;
    let phases = PhaseBreakdown {
        frames: 0,
        input_ns: opt_us("input"),
        systems_ns: opt_us("systems"),
        layout_ns: opt_us("layout"),
        render_ns: opt_us("render"),
        flush_ns: opt_us("flush"),
        seed_prev_ns: opt_us("seedPrev"),
    };

    let d = val.get("dirty").cloned().unwrap_or_else(|| json!({}));
    let sample_rects = d
        .get("rects")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| {
                    let a = r.as_array()?;
                    if a.len() == 4 {
                        Some([
                            a[0].as_u64()? as u16,
                            a[1].as_u64()? as u16,
                            a[2].as_u64()? as u16,
                            a[3].as_u64()? as u16,
                        ])
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let dirty = DirtySummary {
        avg_dirty_px: d.get("avgPx").and_then(Value::as_f64).unwrap_or(0.0),
        max_dirty_px: d.get("maxPx").and_then(Value::as_u64).unwrap_or(0),
        dirty_ratio: d.get("ratio").and_then(Value::as_f64).unwrap_or(0.0),
        sample_rects,
    };

    let tp = val.get("throughput").ok_or("missing throughput object")?;
    let tp_val = num(tp, "value")?;
    let throughput = ThroughputMetric::new(spec.id, spec.throughput_unit, tp_val);

    let memory = val.get("memory").and_then(Value::as_object).map(|m| {
        let peak_internal_bytes = m
            .get("peakInternalBytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let peak_external_bytes = m
            .get("peakExternalBytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let peak_total_bytes = m
            .get("peakTotalBytes")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| peak_internal_bytes.saturating_add(peak_external_bytes));
        MemorySummary {
            peak_internal_bytes,
            peak_external_bytes,
            peak_total_bytes,
            steady_allocs_per_frame: m
                .get("steadyAllocsPerFrame")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            steady_alloc_bytes_per_frame: m
                .get("steadyAllocBytesPerFrame")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
        }
    });

    let category = spec.category;
    Ok(BenchReport {
        id: spec.id,
        category,
        profile: tier,
        timing,
        phases,
        dirty,
        throughput,
        submetrics: Vec::new(),
        fb_hash,
        memory,
    })
}

#[derive(Default)]
struct TierGoldenSet {
    std_sdf: Option<String>,
    nostd_2x2: Option<String>,
    crisp_std: Option<String>,
    crisp_no_quad_aa: Option<String>,
    band_std: Option<String>,
    band_crisp: Option<String>,
}

impl TierGoldenSet {
    fn from_json(obj: &Map<String, Value>) -> Self {
        let get = |k: &str| obj.get(k).and_then(Value::as_str).map(ToOwned::to_owned);
        Self {
            std_sdf: get("goldenFbHash"),
            nostd_2x2: get("goldenFbHashNoStd"),
            crisp_std: get("goldenFbHashCrisp"),
            crisp_no_quad_aa: get("goldenFbHashCrispNoQuadAa"),
            band_std: get("goldenFbHashBand"),
            band_crisp: get("goldenFbHashBandCrisp"),
        }
    }

    fn resolve(&self, quad_aa_mode: &str, quality_mode: &str, is_banded: bool) -> Option<&String> {
        if quality_mode == "crisp" {
            if is_banded && let Some(ref h) = self.band_crisp {
                return Some(h);
            }
            if quad_aa_mode == "none" {
                self.crisp_no_quad_aa.as_ref().or(self.crisp_std.as_ref())
            } else {
                self.crisp_std.as_ref()
            }
        } else {
            if is_banded && let Some(ref h) = self.band_std {
                return Some(h);
            }
            if quad_aa_mode == "nostd-2x2" {
                self.nostd_2x2.as_ref().or(self.std_sdf.as_ref())
            } else {
                self.std_sdf.as_ref()
            }
        }
    }
}

struct GoldenHashes {
    current: BTreeMap<(String, String), TierGoldenSet>,
    by_version: BTreeMap<(String, String, String), TierGoldenSet>,
}

impl GoldenHashes {
    fn expected(
        &self,
        id: &str,
        tier: &str,
        quad_aa_mode: &str,
        quality_mode: &str,
        is_banded: bool,
        mirui_version: Option<&str>,
    ) -> Option<&String> {
        if let Some(ver) = mirui_version
            && let Some(set) =
                self.by_version
                    .get(&(ver.to_string(), id.to_string(), tier.to_string()))
        {
            return set.resolve(quad_aa_mode, quality_mode, is_banded);
        }
        self.current
            .get(&(id.to_string(), tier.to_string()))
            .and_then(|set| set.resolve(quad_aa_mode, quality_mode, is_banded))
    }
}

fn load_golden_hashes(root: &Path) -> Result<GoldenHashes> {
    let scenes_path = root.join("docs/data/benchmarks/scenes.json");
    let raw = fs::read_to_string(&scenes_path).map_err(|e| {
        format!(
            "failed to read {} (run `cargo xtask bench export-assets` first): {e}",
            scenes_path.display()
        )
    })?;
    let doc: Value = serde_json::from_str(&raw)?;
    let mut current = BTreeMap::new();
    let mut by_version = BTreeMap::new();
    let benches = doc
        .get("benchmarks")
        .and_then(Value::as_array)
        .ok_or("scenes.json missing benchmarks array")?;
    for b in benches {
        let id = b
            .get("id")
            .and_then(Value::as_str)
            .ok_or("benchmark missing id")?;
        if let Some(tiers) = b.get("tiers").and_then(Value::as_object) {
            for (tier_name, tval) in tiers {
                if let Some(tobj) = tval.as_object() {
                    current.insert(
                        (id.to_string(), tier_name.clone()),
                        TierGoldenSet::from_json(tobj),
                    );
                    if let Some(bv) = tobj.get("byVersion").and_then(Value::as_object) {
                        for (ver, vval) in bv {
                            if let Some(vobj) = vval.as_object() {
                                by_version.insert(
                                    (ver.clone(), id.to_string(), tier_name.clone()),
                                    TierGoldenSet::from_json(vobj),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(GoldenHashes {
        current,
        by_version,
    })
}

fn import_profile(root: &Path, args: &[String]) -> Result {
    let mut profile_id = String::new();
    let mut family = String::new();
    let mut title_en = String::new();
    let mut title_zh = String::new();
    let mut chip = String::new();
    let mut primary_tier = String::new();
    let mut hardware_json: Option<String> = None;
    let mut layer_id = String::new();
    let mut label_en = String::new();
    let mut label_zh = String::new();
    let mut tier_str = String::new();
    let mut build_flags = String::new();
    let mut notes_en = String::new();
    let mut notes_zh = String::new();
    let mut is_primary = false;
    let mut is_nostd = false;
    let mut is_crisp = false;
    let mut no_quad_aa = false;
    let mut mirui_version = env!("CARGO_PKG_VERSION").to_string();
    let mut preset_filter: Option<String> = None;
    let mut fp_opts = FootprintOpts::default();
    let mut in_path = String::new();
    let mut out_path = String::new();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next = |idx: &mut usize| -> Result<String> {
            *idx += 1;
            args.get(*idx)
                .cloned()
                .ok_or_else(|| format!("missing value for `{flag}`").into())
        };
        match flag {
            "--profile" => profile_id = next(&mut i)?,
            "--family" => family = next(&mut i)?,
            "--title-en" => title_en = next(&mut i)?,
            "--title-zh" => title_zh = next(&mut i)?,
            "--chip" => chip = next(&mut i)?,
            "--primary-tier" => primary_tier = next(&mut i)?,
            "--hardware-json" => hardware_json = Some(next(&mut i)?),
            "--layer" => layer_id = next(&mut i)?,
            "--label-en" => label_en = next(&mut i)?,
            "--label-zh" => label_zh = next(&mut i)?,
            "--tier" => tier_str = next(&mut i)?,
            "--build-flags" => build_flags = next(&mut i)?,
            "--notes-en" => notes_en = next(&mut i)?,
            "--notes-zh" => notes_zh = next(&mut i)?,
            "--is-primary" => is_primary = true,
            "--nostd" => is_nostd = true,
            "--crisp" => is_crisp = true,
            "--no-quad-aa" => no_quad_aa = true,
            "--mirui-version" => mirui_version = next(&mut i)?,
            "--preset" => preset_filter = Some(next(&mut i)?),
            "--elf" => fp_opts.elf_path = Some(next(&mut i)?),
            "--heap-arena-bytes" => fp_opts.heap_arena_bytes = next(&mut i)?.parse()?,
            "--flash-limit" => fp_opts.flash_limit_bytes = Some(next(&mut i)?.parse()?),
            "--internal-ram-limit" => {
                fp_opts.internal_ram_limit_bytes = Some(next(&mut i)?.parse()?);
            }
            "--external-ram-limit" => {
                fp_opts.external_ram_limit_bytes = Some(next(&mut i)?.parse()?);
            }
            "--fast-ram-label" => fp_opts.fast_code_ram_label = Some(next(&mut i)?),
            "--data-ram-label" => fp_opts.static_data_ram_label = Some(next(&mut i)?),
            "--ext-ram-label" => fp_opts.external_ram_label = Some(next(&mut i)?),
            "--fb-location" => fp_opts.fb_location = Some(next(&mut i)?),
            "--band-height" => fp_opts.band_height = Some(next(&mut i)?.parse()?),
            "--in" => in_path = next(&mut i)?,
            "--out" => out_path = next(&mut i)?,
            other => return Err(format!("unknown import option `{other}`").into()),
        }
        i += 1;
    }

    if profile_id.is_empty() || layer_id.is_empty() || tier_str.is_empty() || in_path.is_empty() {
        return Err(
            "usage: cargo xtask bench import --profile <id> --layer <id> --tier <compact|embedded|rich> --in <uart.log> [--crisp] [--no-quad-aa] [--preset <name>] [--out <path>]"
                .into(),
        );
    }

    let tier = parse_profile_tier(&tier_str)?;
    let quality_mode = if is_crisp { "crisp" } else { "standard" };
    let quad_aa_mode = if no_quad_aa {
        "none"
    } else if is_nostd {
        "nostd-2x2"
    } else {
        "std-sdf"
    };
    let out_file = if out_path.is_empty() {
        root.join(format!("docs/data/benchmarks/{profile_id}.json"))
    } else {
        PathBuf::from(out_path)
    };
    let golden = load_golden_hashes(root)?;
    let raw_log = fs::read_to_string(&in_path)?;

    // Parse framed JSON lines between @@BENCH_BEGIN@@ and @@BENCH_END@@ (or plain JSON lines if no markers).
    let has_markers = raw_log.contains("@@BENCH_BEGIN@@");
    let mut inside = !has_markers;
    let mut active_preset: Option<String> = None;
    let mut parsed_values: Vec<Value> = Vec::new();
    let mut device_meta: Option<Value> = None;

    for raw_line in raw_log.lines() {
        let line = raw_line.trim();
        if line.contains("@@BENCH_BEGIN@@") {
            inside = true;
            continue;
        }
        if line.contains("@@BENCH_END@@") {
            inside = false;
            continue;
        }
        if !inside {
            continue;
        }
        if let Some(meta_str) = line.strip_prefix("@@BENCH_META@@") {
            let trimmed = meta_str.trim();
            device_meta = Some(serde_json::from_str(trimmed)?);
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@AB_PRESET:")
            && let Some(tag) = rest.strip_suffix("@@")
        {
            active_preset = Some(tag.trim().to_string());
            continue;
        }
        if let Some(ref want) = preset_filter
            && active_preset.as_deref() != Some(want.as_str())
        {
            continue;
        }
        if let Some(json_str) = line.strip_prefix("@@BENCH_ITEM@@") {
            let v: Value = serde_json::from_str(json_str.trim())?;
            parsed_values.push(v);
            continue;
        }
        if line.starts_with('{') && line.ends_with('}') && line.contains("\"id\"") {
            let v: Value = serde_json::from_str(line)?;
            parsed_values.push(v);
        }
    }

    if parsed_values.is_empty() {
        return Err(match preset_filter {
            Some(ref p) => {
                format!("no benchmark JSON records found for preset `{p}` in `{in_path}`").into()
            }
            None => format!("no benchmark JSON records found in `{in_path}`").into(),
        });
    }

    // Validate every item & strictly verify fbHash against golden host reference!
    let mut reports: Vec<BenchReport> = Vec::with_capacity(parsed_values.len());
    for val in &parsed_values {
        let report = json_to_report(val, tier)?;
        let spec = find_spec(report.id).expect("verified spec");
        if spec.visual {
            let is_banded = fp_opts.band_height.is_some();
            let expected = golden
                .expected(
                    report.id,
                    tier.as_str(),
                    quad_aa_mode,
                    quality_mode,
                    is_banded,
                    Some(mirui_version.as_str()),
                )
                .ok_or_else(|| {
                    format!(
                        "missing goldenFbHash in scenes.json for ({}, {}, {}, {})",
                        report.id,
                        tier.as_str(),
                        quality_mode,
                        quad_aa_mode
                    )
                })?;
            let actual = format!("{:016x}", report.fb_hash);
            if &actual != expected {
                return Err(format!(
                    "fbHash MISMATCH for `{}` on tier `{}` ({}/{}): device={} != golden={}",
                    report.id,
                    tier.as_str(),
                    quality_mode,
                    quad_aa_mode,
                    actual,
                    expected
                )
                .into());
            }
        }
        reports.push(report);
    }

    let card = ScoreCard::compute(tier, &reports);
    println!(
        "✅ Verified {} benchmarks (100% golden fbHash match, {}/{}) for {}:{} [{}] -> mirui Score v1 = {} (Stability {}/100)",
        reports.len(),
        quality_mode,
        quad_aa_mode,
        profile_id,
        layer_id,
        tier.as_str(),
        card.total_score,
        card.stability
    );

    let memory_footprint = build_footprint_json(tier, &reports, &fp_opts)?;
    let mut new_layer = json!({
        "id": layer_id,
        "labelEn": if label_en.is_empty() { layer_id.clone() } else { label_en },
        "labelZh": if label_zh.is_empty() { layer_id.clone() } else { label_zh },
        "tier": tier.as_str(),
        "qualityMode": quality_mode,
        "quadAaMode": quad_aa_mode,
        "isPrimary": is_primary,
        "buildFlags": build_flags,
        "notesEn": notes_en,
        "notesZh": notes_zh,
        "deviceMeta": device_meta,
        "scorecard": scorecard_to_json(&card),
        "results": parsed_values,
    });
    if let Some(lines) = fp_opts.band_height {
        new_layer["bandHeight"] = json!(lines);
    }
    if let Some(fp) = memory_footprint {
        new_layer["memoryFootprint"] = fp;
    }

    // Upsert into existing profile file if present.
    let mut doc: Value = if out_file.exists() {
        serde_json::from_str(&fs::read_to_string(&out_file)?)?
    } else {
        let hw = match hardware_json {
            Some(ref s) => serde_json::from_str(s)?,
            None => json!({}),
        };
        json!({
            "schemaVersion": SCHEMA_VERSION,
            "kind": "device-profile",
            "profileId": profile_id,
            "family": if family.is_empty() {
                profile_id.split('-').next().unwrap_or("other").to_string()
            } else {
                family.clone()
            },
            "titleEn": if title_en.is_empty() { profile_id.clone() } else { title_en.clone() },
            "titleZh": if title_zh.is_empty() { profile_id.clone() } else { title_zh.clone() },
            "chip": if chip.is_empty() { profile_id.clone() } else { chip.clone() },
            "primaryTier": if primary_tier.is_empty() { tier.as_str().to_string() } else { primary_tier.clone() },
            "miruiVersion": mirui_version,
            "hardware": hw,
            "layers": [],
        })
    };

    if !family.is_empty() {
        doc["family"] = Value::String(family);
    }
    if !title_en.is_empty() {
        doc["titleEn"] = Value::String(title_en);
    }
    if !title_zh.is_empty() {
        doc["titleZh"] = Value::String(title_zh);
    }
    if !chip.is_empty() {
        doc["chip"] = Value::String(chip);
    }
    if !primary_tier.is_empty() {
        doc["primaryTier"] = Value::String(primary_tier);
    }
    if let Some(ref s) = hardware_json {
        doc["hardware"] = serde_json::from_str(s)?;
    }
    doc["miruiVersion"] = Value::String(mirui_version);

    let layers = doc
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .ok_or("profile JSON missing layers array")?;
    if let Some(existing) = layers
        .iter_mut()
        .find(|l| l.get("id").and_then(Value::as_str) == Some(layer_id.as_str()))
    {
        *existing = new_layer;
    } else {
        layers.push(new_layer);
    }

    if let Some(parent) = out_file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        &out_file,
        format!("{}\n", serde_json::to_string_pretty(&doc)?),
    )?;
    println!("Wrote {}", out_file.display());
    Ok(())
}

/// Attach or refresh static ELF + runtime memory footprint metadata on an existing profile layer
/// without re-importing timing results (useful for updating ELF section budgets across ladder steps).
fn patch_footprint(root: &Path, args: &[String]) -> Result {
    let mut profile_id = String::new();
    let mut layer_id = String::new();
    let mut fp_opts = FootprintOpts::default();

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next = |idx: &mut usize| -> Result<String> {
            *idx += 1;
            args.get(*idx)
                .cloned()
                .ok_or_else(|| format!("missing value for `{flag}`").into())
        };
        match flag {
            "--profile" => profile_id = next(&mut i)?,
            "--layer" => layer_id = next(&mut i)?,
            "--elf" => fp_opts.elf_path = Some(next(&mut i)?),
            "--heap-arena-bytes" => fp_opts.heap_arena_bytes = next(&mut i)?.parse()?,
            "--flash-limit" => fp_opts.flash_limit_bytes = Some(next(&mut i)?.parse()?),
            "--internal-ram-limit" => {
                fp_opts.internal_ram_limit_bytes = Some(next(&mut i)?.parse()?);
            }
            "--external-ram-limit" => {
                fp_opts.external_ram_limit_bytes = Some(next(&mut i)?.parse()?);
            }
            "--fast-ram-label" => fp_opts.fast_code_ram_label = Some(next(&mut i)?),
            "--data-ram-label" => fp_opts.static_data_ram_label = Some(next(&mut i)?),
            "--ext-ram-label" => fp_opts.external_ram_label = Some(next(&mut i)?),
            "--fb-location" => fp_opts.fb_location = Some(next(&mut i)?),
            other => return Err(format!("unknown patch-footprint option `{other}`").into()),
        }
        i += 1;
    }

    if profile_id.is_empty() || layer_id.is_empty() {
        return Err(
            "usage: cargo xtask bench patch-footprint --profile <id> --layer <id> --elf <path> [...]"
                .into(),
        );
    }

    let path = root.join(format!("docs/data/benchmarks/{profile_id}.json"));
    let mut doc: Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
    let layers = doc
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .ok_or("profile missing layers")?;
    let layer = layers
        .iter_mut()
        .find(|l| l.get("id").and_then(Value::as_str) == Some(layer_id.as_str()))
        .ok_or_else(|| format!("layer `{layer_id}` not found in `{profile_id}`"))?;
    let tier = parse_profile_tier(
        layer
            .get("tier")
            .and_then(Value::as_str)
            .ok_or("layer missing tier")?,
    )?;
    let results_arr = layer
        .get("results")
        .and_then(Value::as_array)
        .ok_or("layer missing results")?;
    let mut reports = Vec::with_capacity(results_arr.len());
    for item in results_arr {
        reports.push(json_to_report(item, tier)?);
    }
    let fp = build_footprint_json(tier, &reports, &fp_opts)?
        .ok_or("patch-footprint produced no footprint data (pass --elf)")?;
    layer["memoryFootprint"] = fp.clone();
    fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&doc)?))?;
    println!(
        "Patched memoryFootprint on {}:{} -> {}",
        profile_id, layer_id, fp
    );
    Ok(())
}

fn verify_all(root: &Path) -> Result {
    let data_root = root.join("docs/data/benchmarks");
    let public_root = root.join("docs/public");
    let scenes_path = data_root.join("scenes.json");
    let scenes: Value = serde_json::from_str(&fs::read_to_string(&scenes_path)?)?;

    if scenes.get("schemaVersion").and_then(Value::as_u64) != Some(u64::from(SCHEMA_VERSION)) {
        return Err("scenes.json has unsupported schemaVersion".into());
    }

    let benchmarks = scenes
        .get("benchmarks")
        .and_then(Value::as_array)
        .ok_or("scenes.json missing benchmarks array")?;
    if benchmarks.len() != ALL_BENCHMARKS.len() {
        return Err(format!(
            "scenes.json has {} benchmarks, expected {}",
            benchmarks.len(),
            ALL_BENCHMARKS.len()
        )
        .into());
    }

    let mut png_count = 0usize;
    let golden = load_golden_hashes(root)?;
    for b in benchmarks {
        let id = b.get("id").and_then(Value::as_str).ok_or("missing id")?;
        let snippet = b.get("snippet").and_then(Value::as_str).unwrap_or("");
        if snippet.trim().is_empty() {
            return Err(format!("scenes.json benchmark `{id}` has empty snippet").into());
        }
        let visual = b.get("visual").and_then(Value::as_bool).unwrap_or(false);
        if visual {
            let tiers = b
                .get("tiers")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("visual benchmark `{id}` missing tiers"))?;
            for p in BenchProfile::ALL {
                let t = tiers.get(p.as_str()).ok_or_else(|| {
                    format!("visual benchmark `{id}` missing tier `{}`", p.as_str())
                })?;
                for key in ["png", "pngCrisp"] {
                    let png_rel = t
                        .get(key)
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("missing {key} for `{id}` tier `{}`", p.as_str()))?;
                    let png_abs = public_root.join(png_rel.trim_start_matches('/'));
                    let bytes = fs::read(&png_abs).map_err(|e| {
                        format!(
                            "missing PNG `{}` referenced by scenes.json: {e}",
                            png_abs.display()
                        )
                    })?;
                    if bytes.len() < 64 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
                        return Err(
                            format!("invalid PNG signature in `{}`", png_abs.display()).into()
                        );
                    }
                    png_count += 1;
                }
            }
        }
    }

    let mut verified_profiles = 0usize;
    let mut verified_layers = 0usize;
    for entry in fs::read_dir(&data_root)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if fname == "scenes.json" {
            continue;
        }
        let doc: Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
        let kind = doc.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind == "mirvm-host" {
            let sections = doc
                .get("sections")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{fname}: missing sections array"))?;
            if sections.len() != 9 {
                return Err(format!(
                    "{fname}: expected 9 VM benchmark sections, got {}",
                    sections.len()
                )
                .into());
            }
            verified_profiles += 1;
            continue;
        }
        if kind != "device-profile" {
            return Err(format!("{fname}: unknown profile kind `{kind}`").into());
        }

        let profile_ver = doc.get("miruiVersion").and_then(Value::as_str);
        let layers = doc
            .get("layers")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{fname}: missing layers"))?;
        if layers.is_empty() {
            return Err(format!("{fname}: layers array is empty").into());
        }
        for layer in layers {
            let layer_id = layer.get("id").and_then(Value::as_str).unwrap_or("?");
            let tier_str = layer
                .get("tier")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{fname}:{layer_id}: missing tier"))?;
            let tier = parse_profile_tier(tier_str)?;
            let results = layer
                .get("results")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{fname}:{layer_id}: missing results"))?;
            let quad_aa_mode = layer
                .get("quadAaMode")
                .and_then(Value::as_str)
                .unwrap_or("std-sdf");
            let quality_mode = layer
                .get("qualityMode")
                .and_then(Value::as_str)
                .unwrap_or("standard");
            let is_banded = layer.get("bandHeight").and_then(Value::as_u64).unwrap_or(0) > 0;
            let mut reports = Vec::with_capacity(results.len());
            for item in results {
                let r = json_to_report(item, tier)?;
                if r.category != BenchCategory::CoreEcs && r.category != BenchCategory::Diagnostics
                {
                    let expected = golden
                        .expected(
                            r.id,
                            tier.as_str(),
                            quad_aa_mode,
                            quality_mode,
                            is_banded,
                            profile_ver,
                        )
                        .ok_or_else(|| {
                            format!(
                                "{fname}:{layer_id}: missing golden for {} ({}/{})",
                                r.id, quality_mode, quad_aa_mode
                            )
                        })?;
                    let actual = format!("{:016x}", r.fb_hash);
                    if &actual != expected {
                        return Err(format!(
                            "{fname}:{layer_id}: fbHash mismatch on `{}` ({}/{}: {} != {})",
                            r.id, quality_mode, quad_aa_mode, actual, expected
                        )
                        .into());
                    }
                }
                reports.push(r);
            }
            let recomputed = ScoreCard::compute(tier, &reports);
            let stored_score = layer
                .get("scorecard")
                .and_then(|s| s.get("totalScore"))
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{fname}:{layer_id}: missing scorecard.totalScore"))?;
            let stored_stab = layer
                .get("scorecard")
                .and_then(|s| s.get("stability"))
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{fname}:{layer_id}: missing scorecard.stability"))?;
            if stored_score != u64::from(recomputed.total_score)
                || stored_stab != u64::from(recomputed.stability)
            {
                return Err(format!(
                    "{fname}:{layer_id}: stored score ({stored_score}, S:{stored_stab}) != recomputed ({}, S:{})",
                    recomputed.total_score, recomputed.stability
                )
                .into());
            }
            verified_layers += 1;
        }
        verified_profiles += 1;
    }

    println!(
        "✅ bench verify passed: {} benchmarks, {} PNGs, {} profiles, {} layers (100% golden fbHash & score match)",
        benchmarks.len(),
        png_count,
        verified_profiles,
        verified_layers
    );
    Ok(())
}

/// Export side-by-side visual comparison PNGs to `.local/screenshots/quality-ab/` across
/// quality & font-strike presets (Standard vs Multi-Strike A4 vs Multi-Strike A1 vs No Path AA vs Hard-Edge Fast).
fn export_quality_ab(root: &Path) -> Result {
    let out_dir = root.join(".local/screenshots/quality-ab");
    fs::create_dir_all(&out_dir)?;

    let presets: &[(&str, SwQuality, BenchFontMode)] = &[
        ("0_standard", SwQuality::STANDARD, BenchFontMode::ScaledA4),
        (
            "1_multi_a4_snap",
            SwQuality::STANDARD.with_snap_pixels(true),
            BenchFontMode::MultiStrikeA4,
        ),
        (
            "2_multi_a1_snap",
            SwQuality::STANDARD.with_snap_pixels(true),
            BenchFontMode::MultiStrikeA1,
        ),
        (
            "3_crisp_a4_no_path_aa",
            SwQuality::CRISP,
            BenchFontMode::MultiStrikeA4,
        ),
        (
            "4_a1_fast_all_off",
            SwQuality::FAST,
            BenchFontMode::MultiStrikeA1,
        ),
    ];

    let scenes: &[&str] = &[
        "scene_orbit_cockpit",
        "scene_chrono_dial",
        "scene_media_console",
        "cap_glyph_render",
        "cap_text_layout",
        "cap_vector_paths",
        "cap_arcs_circles",
        "cap_image_blit",
        "cap_image_rotate_scale",
    ];

    for (tier_name, profile, zoom) in [
        ("embedded", BenchProfile::Embedded, 1usize),
        ("compact", BenchProfile::Compact, 2usize),
    ] {
        let w = usize::from(profile.width());
        let h = usize::from(profile.height());
        let cell_w = w * zoom;
        let cell_h = h * zoom;
        let gap = 8usize;
        let cols = presets.len();
        let sheet_w = cols * cell_w + (cols - 1) * gap;
        let sheet_h = cell_h;

        for &scene_id in scenes {
            let mut sheet = vec![0u8; sheet_w * sheet_h * 4];
            // Fill dark separator background.
            for px in sheet.chunks_exact_mut(4) {
                px.copy_from_slice(&[34, 40, 52, 255]);
            }

            for (col_idx, &(preset_name, quality, font_mode)) in presets.iter().enumerate() {
                let cfg = RunConfig::for_profile(profile)
                    .with_frames(1, 2, 1)
                    .with_quality(quality)
                    .with_font_mode(font_mode);
                let out = run_benchmark(scene_id, cfg, true, None, None)
                    .ok_or_else(|| format!("missing benchmark {scene_id}"))?;
                let snap = out
                    .snapshot
                    .ok_or_else(|| format!("no snapshot for {scene_id}"))?;
                let x_off = col_idx * (cell_w + gap);
                for y in 0..h {
                    for x in 0..w {
                        let s_idx = (y * w + x) * 4;
                        let px = &snap.rgba8888[s_idx..s_idx + 4];
                        for zy in 0..zoom {
                            for zx in 0..zoom {
                                let d_idx =
                                    ((y * zoom + zy) * sheet_w + (x_off + x * zoom + zx)) * 4;
                                sheet[d_idx..d_idx + 4].copy_from_slice(px);
                            }
                        }
                    }
                }
                // Also save individual PNG for exact 1:1 inspection.
                let single_path = out_dir.join(format!("{tier_name}_{scene_id}_{preset_name}.png"));
                save_compressed_png(&single_path, snap.width, snap.height, &snap.rgba8888)?;
            }

            let strip_path = out_dir.join(format!("strip_{tier_name}_{scene_id}.png"));
            save_compressed_png(&strip_path, sheet_w as u16, sheet_h as u16, &sheet)?;
            println!("  wrote {}", strip_path.display());
        }
    }

    println!(
        "✅ Exported side-by-side visual comparison strips to {}",
        out_dir.display()
    );
    println!(
        "   Columns (left -> right): 0_standard | 1_multi_a4_snap | 2_multi_a1_snap | 3_a4_snap_no_path_aa | 4_a1_fast_all_off"
    );
    Ok(())
}
