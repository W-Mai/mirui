use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mirx::{
    ChunkFlags, ChunkType, Document, Reader,
    document::EncodeOptions,
    frames::{
        FrameEncoding, FrameEncodingSet, FramePolicy, FrameSequence, FrameStorage, FramesEncoder,
    },
    image::{BufferRequirements, DecodeRequest, SurfaceDescriptor, SurfaceMemoryPlan},
    reader::PayloadLimits,
    types::ByteAlignment,
};

use super::{Result, icu_program, memory, probe_icu};

#[derive(Debug, Eq, PartialEq)]
struct Options {
    inputs: Vec<PathBuf>,
    output: PathBuf,
    format: String,
    timebase: u32,
    duration: u32,
    play_count: u32,
    max_delta_frames: u16,
    tiles: Option<(u32, u32)>,
    input_alignment: ByteAlignment,
    decode_request: DecodeRequest,
    quality: Option<u8>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut inputs = Vec::new();
        let mut output = None;
        let mut format = String::from("rgba8888");
        let mut timebase = 1_000;
        let mut duration = 40;
        let mut play_count = 0;
        let mut max_delta_frames = 8;
        let mut tiles = Some((32, 32));
        let mut input_alignment = ByteAlignment::ONE;
        let mut decode = memory::DecodeArgs::default();
        let mut quality = None;
        let mut cursor = 0;
        while cursor < args.len() {
            let option = args[cursor].as_str();
            let value = args
                .get(cursor + 1)
                .ok_or_else(|| format!("{option} needs a value"))?;
            match option {
                "--in" => inputs.push(PathBuf::from(value)),
                "--out" => output = Some(PathBuf::from(value)),
                "--format" => format = value.to_ascii_lowercase(),
                "--timebase" => {
                    timebase = value.parse().map_err(|_| "--timebase must be positive")?
                }
                "--duration" => {
                    duration = value.parse().map_err(|_| "--duration must be positive")?
                }
                "--play-count" => {
                    play_count = value.parse().map_err(|_| "--play-count must fit u32")?
                }
                "--max-delta-frames" => {
                    max_delta_frames = value
                        .parse()
                        .map_err(|_| "--max-delta-frames must fit u16")?
                }
                "--tile" => tiles = parse_tiles(value)?,
                "--input-align" => {
                    input_alignment = ByteAlignment::new(
                        value
                            .parse()
                            .map_err(|_| "--input-align must be a positive power of two")?,
                    )
                    .map_err(|_| "--input-align must be a positive power of two")?
                }
                "--quality" => {
                    quality = Some(
                        value
                            .parse()
                            .map_err(|_| "--quality must be between 1 and 100")?,
                    )
                }
                _ if decode.parse(option, value)? => {}
                _ => return Err(format!("unexpected argument: {option}").into()),
            }
            cursor += 2;
        }
        if inputs.is_empty() {
            return Err("at least one --in frame is required".into());
        }
        let output = output.ok_or("missing --out")?;
        if !matches!(
            format.as_str(),
            "rgba8888"
                | "rgb888"
                | "rgb565"
                | "rgb565-swapped"
                | "bgra8888"
                | "xrgb8888"
                | "i1"
                | "i2"
                | "i4"
                | "i8"
        ) {
            return Err(format!("unsupported MIRX frame format: {format}").into());
        }
        if timebase == 0 {
            return Err("--timebase must be positive".into());
        }
        if duration == 0 {
            return Err("--duration must be positive".into());
        }
        if quality.is_some_and(|value| !(1..=100).contains(&value)) {
            return Err("--quality must be between 1 and 100".into());
        }
        let decode_request = decode.request()?;
        Ok(Self {
            inputs,
            output,
            format,
            timebase,
            duration,
            play_count,
            max_delta_frames,
            tiles,
            input_alignment,
            decode_request,
            quality,
        })
    }
}

#[derive(Debug)]
struct DecodedFrame {
    surface: SurfaceDescriptor,
    samples: Vec<u8>,
    color_table: Option<Vec<u8>>,
}

#[derive(Debug)]
struct OutputReport {
    memory: SurfaceMemoryPlan,
    contract: memory::ContractReport,
    group_slots: usize,
    workspace: BufferRequirements,
    backup: BufferRequirements,
}

pub fn run(args: &[String]) -> Result {
    probe_icu()?;
    let options = Options::parse(args)?;
    let mut frames = Vec::with_capacity(options.inputs.len());
    for input in &options.inputs {
        frames.push(decode_frame(input, &options.format)?);
    }
    let first = frames.first().expect("validated frame list");
    first
        .surface
        .memory_plan(options.decode_request.requirements())
        .map_err(|error| format!("invalid output requirements: {error:?}"))?;
    for (index, frame) in frames.iter().enumerate().skip(1) {
        if frame.surface != first.surface {
            return Err(format!(
                "frame {index} has surface {:?}, expected {:?}",
                frame.surface, first.surface
            )
            .into());
        }
        if frame.color_table != first.color_table {
            return Err(format!("frame {index} uses a different indexed color table").into());
        }
    }

    let max_delta_frames = options
        .max_delta_frames
        .min(u16::try_from(frames.len().saturating_sub(1)).unwrap_or(u16::MAX));
    let sequence = FrameSequence::new(
        u32::try_from(frames.len()).map_err(|_| "too many input frames")?,
        options.timebase,
        options.duration,
    )
    .map_err(|error| format!("invalid frame sequence: {error:?}"))?
    .with_play_count(options.play_count)
    .with_max_delta_frames(max_delta_frames)
    .map_err(|error| format!("invalid frame sequence: {error:?}"))?;
    let mut profiles = FrameEncodingSet::lossless();
    if let Some(quality) = options.quality {
        profiles = profiles
            .with_quantized_frequency(quality)
            .map_err(|error| format!("invalid frequency quality: {error:?}"))?;
    }
    let mut encoder = FramesEncoder::new(sequence, first.surface)
        .map_err(|error| format!("cannot create frame encoder: {error:?}"))?
        .with_profiles(profiles)
        .map_err(|error| format!("invalid frame profiles: {error:?}"))?
        .with_policy(if options.quality.is_some() {
            FramePolicy::new(max_delta_frames).allow_lossy()
        } else {
            FramePolicy::new(max_delta_frames)
        })
        .map_err(|error| format!("invalid frame policy: {error:?}"))?
        .with_input_alignment(options.input_alignment)
        .map_err(|error| format!("invalid frame input alignment: {error:?}"))?;
    encoder = match options.tiles {
        Some((width, height)) => encoder
            .with_tiles(width, height)
            .map_err(|error| format!("invalid frame tile geometry: {error:?}"))?,
        None => encoder
            .without_tiles()
            .map_err(|error| format!("cannot disable frame tiles: {error:?}"))?,
    };
    if let Some(color_table) = &first.color_table {
        encoder = encoder
            .with_color_table(color_table)
            .map_err(|error| format!("invalid frame color table: {error:?}"))?;
    }
    for (index, frame) in frames.iter().enumerate() {
        encoder
            .push(&frame.samples)
            .map_err(|error| format!("cannot encode frame {index}: {error:?}"))?;
    }
    let encoded = encoder
        .finish()
        .map_err(|error| format!("cannot finish frame sequence: {error:?}"))?;
    let reports = encoded.reports().to_vec();
    let mut document = Document::new();
    let frames_id = document
        .push_frames_with_flags(&encoded, ChunkFlags::CRITICAL)
        .map_err(|error| format!("cannot add encoded frames: {error:?}"))?;
    document
        .set_primary(frames_id)
        .map_err(|error| format!("cannot select encoded frames: {error:?}"))?;
    let bytes = document
        .encode(&EncodeOptions::new())
        .map_err(|error| format!("cannot encode FRAMES container: {error:?}"))?;
    let output_report = inspect_output(&bytes, options.decode_request)?;
    fs::write(&options.output, &bytes)?;

    println!(
        "generated {} ({} frames, {}x{}, {}, {} bytes)",
        options.output.display(),
        frames.len(),
        first.surface.width(),
        first.surface.height(),
        options.format,
        bytes.len()
    );
    let source_bytes = frames
        .iter()
        .map(|frame| frame.samples.len())
        .sum::<usize>();
    let policy = options.quality.map_or_else(
        || String::from("lossless"),
        |quality| format!("lossy allowed, frequency quality {quality}"),
    );
    println!(
        "  storage: {} source B -> {} MIRX B ({:.3}x), policy {policy}",
        source_bytes,
        bytes.len(),
        bytes.len() as f64 / source_bytes as f64,
    );
    println!(
        "  access: recovery <= {} frames, runtime {}",
        max_delta_frames,
        runtime_path(first.surface),
    );
    output_report.contract.print();
    println!(
        "  buffers: canvas {} B @ {} B, codec workspace {} B @ {} B, backup {} B @ {} B, group slots {}",
        output_report.memory.byte_len(),
        output_report.memory.base_alignment(),
        output_report.workspace.byte_len(),
        output_report.workspace.base_alignment(),
        output_report.backup.byte_len(),
        output_report.backup.base_alignment(),
        output_report.group_slots,
    );
    for (index, plane) in output_report.memory.planes().enumerate() {
        println!(
            "  plane {index}: offset {} B, stride {} B, allocation {}x{}",
            plane.data_offset(),
            plane.stride(),
            plane.allocation_width(),
            plane.allocation_height(),
        );
    }
    for report in &reports {
        println!(
            "  frame {}: {} / {}, body {} B, stored {} B, recovery {}",
            report.frame(),
            storage_name(report.storage()),
            report.encoding().map_or("none", encoding_name),
            report.encoded_bytes(),
            report.stored_bytes(),
            report.delta_frames()
        );
    }
    Ok(())
}

fn decode_frame(path: &Path, format: &str) -> Result<DecodedFrame> {
    let input = path.to_string_lossy().into_owned();
    let result = Command::new(icu_program())
        .args([
            "convert",
            &input,
            "-F",
            "mirx",
            "-C",
            format,
            "--mirx-coding",
            "raw",
            "--output-stride-align",
            "1",
            "--stdout",
        ])
        .output()?;
    if !result.status.success() || result.stdout.is_empty() {
        let detail = String::from_utf8_lossy(&result.stderr);
        return Err(format!("icu failed to decode {}: {}", path.display(), detail.trim()).into());
    }
    let reader = Reader::open(&result.stdout)
        .map_err(|error| format!("icu produced invalid MIRX bytes: {error:?}"))?;
    let surface = if let Some(image) = reader.flat_image() {
        image
            .surface()
            .map_err(|error| format!("generated FLAT image is invalid: {error:?}"))?
    } else {
        let primary = reader.primary().ok_or("icu output has no primary IMAGE")?;
        primary
            .image()
            .map_err(|error| format!("generated IMAGE is invalid: {error:?}"))?
            .ok_or("icu output primary is not IMAGE")?
            .raw()
            .ok_or("icu returned encoded storage while raw samples were requested")?
    };
    let mut samples = Vec::with_capacity(surface.surface().tight_byte_len().unwrap_or(0) as usize);
    for plane in surface.planes() {
        for row in plane
            .rows()
            .map_err(|error| format!("cannot read generated plane rows: {error:?}"))?
        {
            samples.extend_from_slice(row);
        }
    }
    Ok(DecodedFrame {
        surface: surface.surface(),
        samples,
        color_table: surface.color_table().map(|table| table.as_bytes().to_vec()),
    })
}

fn inspect_output(bytes: &[u8], request: DecodeRequest) -> Result<OutputReport> {
    let reader = Reader::open(bytes)
        .map_err(|error| format!("generated FRAMES container is invalid: {error:?}"))?;
    reader
        .validate_known_payloads(&PayloadLimits::HOST)
        .map_err(|error| format!("generated FRAMES preflight failed: {error:?}"))?;
    let entry = reader
        .primary()
        .ok_or("generated container has no primary FRAMES chunk")?;
    if entry.chunk_type() != ChunkType::FRAMES {
        return Err("generated container primary is not FRAMES".into());
    }
    let frames = entry
        .frames(&PayloadLimits::HOST)
        .map_err(|error| format!("generated FRAMES payload is invalid: {error:?}"))?
        .ok_or("generated chunk type is not FRAMES")?;
    frames
        .validate_data()
        .map_err(|error| format!("generated FRAMES DATA is invalid: {error:?}"))?;
    let mut group_slots = vec![None; frames.group_count()];
    let plan = frames
        .playback_plan_for(request, &PayloadLimits::HOST, &mut group_slots)
        .map_err(|error| format!("generated FRAMES playback plan failed: {error:?}"))?;
    Ok(OutputReport {
        memory: plan.memory_plan(),
        contract: memory::ContractReport::new(
            plan.request(),
            plan.input_alignment(),
            plan.input_addresses_are_aligned(),
        ),
        group_slots: plan.group_workspace_len(),
        workspace: plan.workspace_requirements(),
        backup: plan.backup_requirements(),
    })
}

fn runtime_path(surface: SurfaceDescriptor) -> &'static str {
    match surface.sample_layout() {
        mirx::image::SampleLayout::RGB565
        | mirx::image::SampleLayout::RGB565_SWAPPED
        | mirx::image::SampleLayout::RGB888
        | mirx::image::SampleLayout::XRGB8888
        | mirx::image::SampleLayout::RGBA8888
        | mirx::image::SampleLayout::BGRA8888 => "mirui borrowed Texture",
        _ => "mirx decoded surface; backend conversion required",
    }
}

fn parse_tiles(value: &str) -> Result<Option<(u32, u32)>> {
    if value.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let (width, height) = value
        .split_once(['x', 'X'])
        .ok_or("--tile must use <width>x<height> or none")?;
    let width = width.parse::<u32>().map_err(|_| "invalid tile width")?;
    let height = height.parse::<u32>().map_err(|_| "invalid tile height")?;
    if width == 0 || height == 0 {
        return Err("tile dimensions must be positive".into());
    }
    Ok(Some((width, height)))
}

fn storage_name(storage: FrameStorage) -> &'static str {
    match storage {
        FrameStorage::Omitted => "omitted",
        FrameStorage::Keyframe => "keyframe",
        FrameStorage::Sparse => "sparse",
        FrameStorage::Delta => "delta",
    }
}

fn encoding_name(encoding: FrameEncoding) -> &'static str {
    match encoding {
        FrameEncoding::Raw => "raw",
        FrameEncoding::Rle => "rle",
        FrameEncoding::Pixel => "pixel",
        FrameEncoding::Lz4 => "lz4",
        FrameEncoding::FrequencyReversible => "frequency-reversible",
        FrameEncoding::FrequencyQuantized(_) => "frequency-quantized",
        FrameEncoding::Delta => "frame-delta",
    }
}

#[cfg(test)]
#[path = "../../tests/unit/gen_mirx/frames.rs"]
mod tests;
