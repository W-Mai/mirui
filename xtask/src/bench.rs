use std::collections::BTreeMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::Command;

use mirui_bench::{
    ALL_BENCHMARKS, BenchCategory, BenchProfile, BenchReport, DirtySummary, PhaseBreakdown,
    RunConfig, SCORE_VERSION, ScoreCard, ScorePillar, ThroughputMetric, TimingSummary, find_spec,
    run_suite,
};
use serde_json::{Map, Value, json};

use super::{Result, bench_assets};

const SCHEMA_VERSION: u32 = 1;

pub fn run(args: &[String]) -> Result {
    let root = PathBuf::from(super::project_root());
    match args.first().map(String::as_str) {
        Some("gen-assets") => bench_assets::generate_assets(&root),
        Some("export-assets") => export_assets(&root),
        Some("import") => import_profile(&root, &args[1..]),
        Some("verify") => verify_all(&root),
        _ => Err("usage: cargo xtask bench <gen-assets|export-assets|import|verify>".into()),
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

/// Collect authoritative `no_std + quad-aa` golden FNV-64 framebuffer hashes by running
/// `mirui-bench`'s host `nostd_golden` helper (which builds `mirui` with `no_std` 2×2 quad AA).
fn collect_nostd_golden_hashes(root: &Path) -> Result<BTreeMap<(String, String), String>> {
    println!("==> Collecting host no_std + quad-aa golden hashes ...");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let output = Command::new(cargo)
        .current_dir(root)
        .args([
            "run",
            "--release",
            "-p",
            "mirui-bench",
            "--no-default-features",
            "--features",
            "quad-aa,mirvm",
            "--example",
            "nostd_golden",
        ])
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("nostd_golden failed: {stderr}").into());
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
        return Err("nostd_golden produced no hashes".into());
    }
    Ok(map)
}

fn export_assets(root: &Path) -> Result {
    let snippets = extract_snippets(root)?;
    let nostd_golden = collect_nostd_golden_hashes(root)?;
    let public_root = root.join("docs/public/benchmarks");
    let data_root = root.join("docs/data/benchmarks");
    fs::create_dir_all(&public_root)?;
    fs::create_dir_all(&data_root)?;

    let mut per_tier_reports: BTreeMap<&'static str, Vec<BenchReport>> = BTreeMap::new();
    // bench_id -> tier -> metadata JSON
    let mut golden_by_bench: BTreeMap<String, Map<String, Value>> = BTreeMap::new();

    for profile in BenchProfile::ALL {
        let tier_slug = profile.as_str();
        let tier_dir = public_root.join(tier_slug);
        fs::create_dir_all(&tier_dir)?;

        println!("==> Running mirui-bench suite on {} ...", profile.label());
        let out = run_suite(
            RunConfig::for_profile(profile),
            true,
            None,
            None,
            |report| {
                println!(
                    "  [{:<8}] {:<26} avg={:8.1}µs  p99={:8.1}µs  {:>8.1} {:<12} hash={:016x}",
                    tier_slug,
                    report.id,
                    report.timing.avg_us(),
                    report.timing.p99_us(),
                    report.throughput.value,
                    report.throughput.unit,
                    report.fb_hash
                );
            },
        );
        println!(
            "  => {} mirui Score v1 = {} (Stability {}/100)",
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
            }
            if let Some(rel_png) = png_paths.get(report.id) {
                tier_obj.insert("png".into(), Value::String(rel_png.clone()));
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
        "miruiVersion": env!("CARGO_PKG_VERSION"),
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

    // Export host software reference profile across all 3 tiers (`host-sw.json`).
    let mut host_layers = Vec::new();
    for p in BenchProfile::ALL {
        let slug = p.as_str();
        let reports = per_tier_reports.get(slug).expect("tier reports");
        let mut items = Vec::with_capacity(reports.len());
        let mut roundtrip_reports = Vec::with_capacity(reports.len());
        for r in reports {
            let val = report_to_json(r)?;
            roundtrip_reports.push(json_to_report(&val, p)?);
            items.push(val);
        }
        // Compute scorecard from the serialized JSON values so `bench verify` matches bit-for-bit.
        let card = ScoreCard::compute(p, &roundtrip_reports);
        host_layers.push(json!({
            "id": format!("host_{slug}"),
            "labelEn": format!("Host SW · {}", p.label()),
            "labelZh": format!("宿主机软件渲染 · {}", p.label()),
            "tier": slug,
            "quadAaMode": "std-sdf",
            "isPrimary": p == BenchProfile::Rich,
            "buildFlags": if cfg!(debug_assertions) { "dev" } else { "release" },
            "scorecard": scorecard_to_json(&card),
            "results": items,
        }));
    }

    let host_doc = json!({
        "schemaVersion": SCHEMA_VERSION,
        "kind": "device-profile",
        "profileId": "host-sw",
        "family": "host",
        "titleEn": "Host Software Reference",
        "titleZh": "宿主机软件渲染参考基线",
        "chip": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "primaryTier": "rich",
        "miruiVersion": env!("CARGO_PKG_VERSION"),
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
        steady_allocs_per_frame: val.get("steadyAllocsPerFrame").and_then(Value::as_f64),
        peak_heap_bytes: val.get("peakHeapBytes").and_then(Value::as_u64),
    })
}

struct GoldenHashes {
    std_sdf: BTreeMap<(String, String), String>,
    nostd_2x2: BTreeMap<(String, String), String>,
}

impl GoldenHashes {
    fn expected(&self, id: &str, tier: &str, nostd: bool) -> Option<&String> {
        let key = (id.to_string(), tier.to_string());
        if nostd {
            self.nostd_2x2.get(&key).or_else(|| self.std_sdf.get(&key))
        } else {
            self.std_sdf.get(&key)
        }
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
    let mut std_sdf = BTreeMap::new();
    let mut nostd_2x2 = BTreeMap::new();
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
                if let Some(hash) = tval.get("goldenFbHash").and_then(Value::as_str) {
                    std_sdf.insert((id.to_string(), tier_name.clone()), hash.to_string());
                }
                if let Some(hash) = tval.get("goldenFbHashNoStd").and_then(Value::as_str) {
                    nostd_2x2.insert((id.to_string(), tier_name.clone()), hash.to_string());
                }
            }
        }
    }
    Ok(GoldenHashes { std_sdf, nostd_2x2 })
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
            "--in" => in_path = next(&mut i)?,
            "--out" => out_path = next(&mut i)?,
            other => return Err(format!("unknown import option `{other}`").into()),
        }
        i += 1;
    }

    if profile_id.is_empty() || layer_id.is_empty() || tier_str.is_empty() || in_path.is_empty() {
        return Err(
            "usage: cargo xtask bench import --profile <id> --layer <id> --tier <compact|embedded|rich> --in <uart.log> [--out <path>]"
                .into(),
        );
    }

    let tier = parse_profile_tier(&tier_str)?;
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
        return Err(format!("no benchmark JSON records found in `{in_path}`").into());
    }

    // Validate every item & strictly verify fbHash against golden host reference!
    let mut reports: Vec<BenchReport> = Vec::with_capacity(parsed_values.len());
    for val in &parsed_values {
        let report = json_to_report(val, tier)?;
        let spec = find_spec(report.id).expect("verified spec");
        if spec.visual {
            let expected = golden
                .expected(report.id, tier.as_str(), is_nostd)
                .ok_or_else(|| {
                    format!(
                        "missing goldenFbHash in scenes.json for ({}, {})",
                        report.id,
                        tier.as_str()
                    )
                })?;
            let actual = format!("{:016x}", report.fb_hash);
            if &actual != expected {
                return Err(format!(
                    "fbHash MISMATCH for `{}` on tier `{}` ({}): device={} != golden={}",
                    report.id,
                    tier.as_str(),
                    if is_nostd { "nostd-2x2" } else { "std-sdf" },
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
        "✅ Verified {} benchmarks (100% golden fbHash match) for {}:{} [{}] -> mirui Score v1 = {} (Stability {}/100)",
        reports.len(),
        profile_id,
        layer_id,
        tier.as_str(),
        card.total_score,
        card.stability
    );

    let new_layer = json!({
        "id": layer_id,
        "labelEn": if label_en.is_empty() { layer_id.clone() } else { label_en },
        "labelZh": if label_zh.is_empty() { layer_id.clone() } else { label_zh },
        "tier": tier.as_str(),
        "quadAaMode": if is_nostd { "nostd-2x2" } else { "std-sdf" },
        "isPrimary": is_primary,
        "buildFlags": build_flags,
        "notesEn": notes_en,
        "notesZh": notes_zh,
        "deviceMeta": device_meta,
        "scorecard": scorecard_to_json(&card),
        "results": parsed_values,
    });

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
            "miruiVersion": env!("CARGO_PKG_VERSION"),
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
    doc["miruiVersion"] = Value::String(env!("CARGO_PKG_VERSION").to_string());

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
                let png_rel = t
                    .get("png")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("missing png for `{id}` tier `{}`", p.as_str()))?;
                let png_abs = public_root.join(png_rel.trim_start_matches('/'));
                let bytes = fs::read(&png_abs).map_err(|e| {
                    format!(
                        "missing PNG `{}` referenced by scenes.json: {e}",
                        png_abs.display()
                    )
                })?;
                if bytes.len() < 64 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
                    return Err(format!("invalid PNG signature in `{}`", png_abs.display()).into());
                }
                png_count += 1;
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
            let is_nostd = layer.get("quadAaMode").and_then(Value::as_str) == Some("nostd-2x2");
            let mut reports = Vec::with_capacity(results.len());
            for item in results {
                let r = json_to_report(item, tier)?;
                if r.category != BenchCategory::CoreEcs && r.category != BenchCategory::Diagnostics
                {
                    let expected =
                        golden
                            .expected(r.id, tier.as_str(), is_nostd)
                            .ok_or_else(|| {
                                format!("{fname}:{layer_id}: missing golden for {}", r.id)
                            })?;
                    let actual = format!("{:016x}", r.fb_hash);
                    if &actual != expected {
                        return Err(format!(
                            "{fname}:{layer_id}: fbHash mismatch on `{}` ({} != {})",
                            r.id, actual, expected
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
