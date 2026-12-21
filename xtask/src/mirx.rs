use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs::{self, File};
use std::io::{self, Write as IoWrite};
use std::path::{Path, PathBuf};

use crc32fast::hash as crc32;
use mirx::{
    ChunkFlags, ChunkType, Document, Layout, PrimaryHints, Reader,
    document::OpenOptions,
    extension::{
        Critical as CriticalAssumption, Extension, Policy as RawChunkPolicy,
        Relocation as RelocationAssumption, ReservedFlags as ReservedBitsPolicy, SourcePolicy,
    },
    reader::{
        PayloadLimits, PayloadLocation, PayloadValidationError, ReadOptions, TrailingBytesPolicy,
    },
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn run(args: &[String]) -> Result {
    match args.first().map(String::as_str) {
        Some("inspect") => inspect_command(&args[1..]),
        Some("validate") => validate_command(&args[1..]),
        Some("extract") => extract_command(&args[1..]),
        Some("insert") => insert_command(&args[1..]),
        Some("replace") => replace_command(&args[1..]),
        Some("remove") => remove_command(&args[1..]),
        Some("move") => move_command(&args[1..]),
        Some("set-primary") => set_primary_command(&args[1..]),
        Some("clear-primary") => clear_primary_command(&args[1..]),
        _ => Err(usage().into()),
    }
}

fn usage() -> &'static str {
    "usage:\n  cargo xtask mirx inspect <file>\n  cargo xtask mirx validate <file> [--known-payloads]\n  cargo xtask mirx extract <file> --index <n> --out <payload> [--expect-type <u16>] [--expect-crc <u32>]\n  cargo xtask mirx insert <file> --type <u16> --payload <path> [--flags <u16>] [raw policy options]\n  cargo xtask mirx replace <file> --index <n> --payload <path> [guards] [raw policy options]\n  cargo xtask mirx remove <file> --index <n> [guards] [raw policy options]\n  cargo xtask mirx move <file> --index <n> (--before <n> | --after <n>) [guards] [raw policy options]\n  cargo xtask mirx set-primary <file> --index <n> [--hints <sample-layout,width,height,stride>] [guards] [raw policy options]\n  cargo xtask mirx clear-primary <file> [guards] [raw policy options]\nguards:\n  --expect-type <u16> --expect-crc <u32>\nraw policy options:\n  --assume-relocatable --assume-critical-understood\n  --assume-relocatable-type <u16> --assume-critical-type <u16>\n  --preserve-reserved-flags | --normalize-reserved-flags"
}

fn inspect_command(args: &[String]) -> Result {
    let [file] = args else {
        return Err(usage().into());
    };
    let path = Path::new(file);
    let bytes = fs::read(path)?;
    let report = inspect_bytes(&bytes).map_err(|error| {
        format!(
            "cannot inspect `{}` as a MIRX document: {error}",
            path.display()
        )
    })?;
    print!("{report}");
    Ok(())
}

fn validate_command(args: &[String]) -> Result {
    let (file, known_payloads) = match args {
        [file] => (file, false),
        [file, option] if option == "--known-payloads" => (file, true),
        _ => return Err(usage().into()),
    };
    let path = Path::new(file);
    let bytes = fs::read(path)?;
    let status = validate_bytes(&bytes, known_payloads)
        .map_err(|error| format!("validation failed for `{}`: {error}", path.display()))?;
    print!("{status}");
    Ok(())
}

fn extract_command(args: &[String]) -> Result {
    let file = args.first().ok_or_else(usage)?;
    let mut index = None;
    let mut out = None;
    let mut expected_type = None;
    let mut expected_crc = None;
    let mut cursor = 1;
    while cursor < args.len() {
        let option = args[cursor].as_str();
        let value = args
            .get(cursor + 1)
            .ok_or_else(|| format!("{option} needs a value"))?;
        match option {
            "--index" => index = Some(parse_usize(value, "index")?),
            "--out" => out = Some(value.as_str()),
            "--expect-type" => expected_type = Some(parse_chunk_type(value)?),
            "--expect-crc" => expected_crc = Some(parse_u32(value, "CRC")?),
            _ => return Err(format!("unexpected argument: {option}").into()),
        }
        cursor += 2;
    }
    let index = index.ok_or("missing --index")?;
    let out = out.ok_or("missing --out")?;
    let input_path = Path::new(file);
    let bytes = fs::read(input_path)?;
    let payload = extract_payload(&bytes, index, expected_type, expected_crc).map_err(|error| {
        format!(
            "cannot extract chunk {index} from `{}`: {error}",
            input_path.display()
        )
    })?;
    fs::write(out, payload)?;
    println!(
        "extracted {} bytes from chunk {} to {}",
        payload.len(),
        index,
        Path::new(out).display()
    );
    Ok(())
}

fn extract_payload(
    bytes: &[u8],
    index: usize,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
) -> std::result::Result<&[u8], String> {
    let options = ReadOptions::new()
        .with_payload_limits(&PayloadLimits::HOST)
        .with_trailing_bytes(TrailingBytesPolicy::Preserve);
    let reader = Reader::open_with(bytes, &options)
        .map_err(|error| format!("container error: {error:?}"))?;
    let chunk = reader
        .chunks()
        .nth(index)
        .ok_or_else(|| format!("index out of bounds: {index} >= {}", reader.chunks().len()))?;
    match expected_type {
        Some(expected) if chunk.chunk_type() != expected => {
            return Err(format!(
                "type mismatch: expected {}, found {}",
                type_name(expected),
                type_name(chunk.chunk_type())
            ));
        }
        _ => {}
    }
    let actual_crc = crc32(chunk.payload());
    match expected_crc {
        Some(expected) if actual_crc != expected => {
            return Err(format!(
                "CRC mismatch: expected 0x{expected:08x}, found 0x{actual_crc:08x}"
            ));
        }
        _ => {}
    }
    Ok(chunk.payload())
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct RawPolicyArgs {
    assume_relocatable: bool,
    assume_critical_understood: bool,
    reserved_flag_bits: ReservedBitsPolicy,
    source_types: Vec<(ChunkType, bool)>,
}

impl RawPolicyArgs {
    fn apply_option(&mut self, option: &str) -> Result<bool> {
        match option {
            "--assume-relocatable" => self.assume_relocatable = true,
            "--assume-critical-understood" => self.assume_critical_understood = true,
            "--preserve-reserved-flags" => {
                if self.reserved_flag_bits == ReservedBitsPolicy::Normalize {
                    return Err("reserved flag policies are mutually exclusive".into());
                }
                self.reserved_flag_bits = ReservedBitsPolicy::Preserve;
            }
            "--normalize-reserved-flags" => {
                if self.reserved_flag_bits == ReservedBitsPolicy::Preserve {
                    return Err("reserved flag policies are mutually exclusive".into());
                }
                self.reserved_flag_bits = ReservedBitsPolicy::Normalize;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn apply_value_option(&mut self, option: &str, value: &str) -> Result<bool> {
        let critical = match option {
            "--assume-relocatable-type" => false,
            "--assume-critical-type" => true,
            _ => return Ok(false),
        };
        self.source_types.push((parse_chunk_type(value)?, critical));
        Ok(true)
    }

    const fn selected_policy(&self) -> RawChunkPolicy {
        RawChunkPolicy::infer()
            .with_relocation(if self.assume_relocatable {
                RelocationAssumption::AssumeRelocatable
            } else {
                RelocationAssumption::Infer
            })
            .with_critical_semantics(if self.assume_critical_understood {
                CriticalAssumption::AssumeCriticalUnderstood
            } else {
                CriticalAssumption::Infer
            })
            .with_reserved_bits(self.reserved_flag_bits)
    }

    fn source_policies(&self) -> Vec<SourcePolicy> {
        self.source_types
            .iter()
            .map(|&(chunk_type, critical)| SourcePolicy {
                chunk_type,
                policy: RawChunkPolicy::infer()
                    .with_relocation(RelocationAssumption::AssumeRelocatable)
                    .with_critical_semantics(if critical {
                        CriticalAssumption::AssumeCriticalUnderstood
                    } else {
                        CriticalAssumption::Infer
                    })
                    .with_reserved_bits(self.reserved_flag_bits),
            })
            .collect()
    }
}

fn insert_command(args: &[String]) -> Result {
    let file = args.first().ok_or_else(usage)?;
    let mut chunk_type = None;
    let mut flags = ChunkFlags::NONE;
    let mut payload_path = None;
    let mut policy = RawPolicyArgs::default();
    let mut cursor = 1;
    while cursor < args.len() {
        let option = args[cursor].as_str();
        if policy.apply_option(option)? {
            cursor += 1;
            continue;
        }
        let value = args
            .get(cursor + 1)
            .ok_or_else(|| format!("{option} needs a value"))?;
        if policy.apply_value_option(option, value)? {
            cursor += 2;
            continue;
        }
        match option {
            "--type" => chunk_type = Some(parse_chunk_type(value)?),
            "--flags" => flags = ChunkFlags::from_bits_retain(parse_u16(value, "flags")?),
            "--payload" => payload_path = Some(value.as_str()),
            _ => return Err(format!("unexpected argument: {option}").into()),
        }
        cursor += 2;
    }
    let chunk_type = chunk_type.ok_or("missing --type")?;
    let payload_path = payload_path.ok_or("missing --payload")?;
    let source_path = Path::new(file);
    let source = fs::read(source_path)?;
    let payload = fs::read(payload_path)?;
    let payload_len = payload.len();
    let output = insert_raw_bytes(
        source,
        chunk_type,
        flags,
        payload,
        policy.selected_policy(),
        &policy.source_policies(),
    )
    .map_err(|error| format!("cannot insert into `{}`: {error}", source_path.display()))?;
    replace_file_atomically(source_path, &output)?;
    println!(
        "inserted type={} flags=0x{:04x} size={} into {}",
        type_name(chunk_type),
        flags.bits(),
        payload_len,
        source_path.display()
    );
    Ok(())
}

fn replace_command(args: &[String]) -> Result {
    let file = args.first().ok_or_else(usage)?;
    let mut index = None;
    let mut payload_path = None;
    let mut expected_type = None;
    let mut expected_crc = None;
    let mut policy = RawPolicyArgs::default();
    let mut cursor = 1;
    while cursor < args.len() {
        let option = args[cursor].as_str();
        if policy.apply_option(option)? {
            cursor += 1;
            continue;
        }
        let value = args
            .get(cursor + 1)
            .ok_or_else(|| format!("{option} needs a value"))?;
        if policy.apply_value_option(option, value)? {
            cursor += 2;
            continue;
        }
        match option {
            "--index" => index = Some(parse_usize(value, "index")?),
            "--payload" => payload_path = Some(value.as_str()),
            "--expect-type" => expected_type = Some(parse_chunk_type(value)?),
            "--expect-crc" => expected_crc = Some(parse_u32(value, "CRC")?),
            _ => return Err(format!("unexpected argument: {option}").into()),
        }
        cursor += 2;
    }
    let index = index.ok_or("missing --index")?;
    let payload_path = payload_path.ok_or("missing --payload")?;
    let source_path = Path::new(file);
    let source = fs::read(source_path)?;
    let payload = fs::read(payload_path)?;
    let payload_len = payload.len();
    let output = replace_raw_bytes(
        source,
        index,
        expected_type,
        expected_crc,
        payload,
        policy.selected_policy(),
        &policy.source_policies(),
    )
    .map_err(|error| {
        format!(
            "cannot replace chunk {index} in `{}`: {error}",
            source_path.display()
        )
    })?;
    replace_file_atomically(source_path, &output)?;
    println!(
        "replaced chunk {} with {} bytes in {}",
        index,
        payload_len,
        source_path.display()
    );
    Ok(())
}

fn remove_command(args: &[String]) -> Result {
    let file = args.first().ok_or_else(usage)?;
    let mut index = None;
    let mut expected_type = None;
    let mut expected_crc = None;
    let mut policy = RawPolicyArgs::default();
    let mut cursor = 1;
    while cursor < args.len() {
        let option = args[cursor].as_str();
        if policy.apply_option(option)? {
            cursor += 1;
            continue;
        }
        let value = args
            .get(cursor + 1)
            .ok_or_else(|| format!("{option} needs a value"))?;
        if policy.apply_value_option(option, value)? {
            cursor += 2;
            continue;
        }
        match option {
            "--index" => index = Some(parse_usize(value, "index")?),
            "--expect-type" => expected_type = Some(parse_chunk_type(value)?),
            "--expect-crc" => expected_crc = Some(parse_u32(value, "CRC")?),
            _ => return Err(format!("unexpected argument: {option}").into()),
        }
        cursor += 2;
    }
    let index = index.ok_or("missing --index")?;
    let source_path = Path::new(file);
    let output = remove_chunk_bytes(
        fs::read(source_path)?,
        index,
        expected_type,
        expected_crc,
        policy.selected_policy(),
        &policy.source_policies(),
    )
    .map_err(|error| {
        format!(
            "cannot remove chunk {index} from `{}`: {error}",
            source_path.display()
        )
    })?;
    replace_file_atomically(source_path, &output)?;
    println!("removed chunk {} from {}", index, source_path.display());
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MovePosition {
    Before(usize),
    After(usize),
}

fn move_command(args: &[String]) -> Result {
    let file = args.first().ok_or_else(usage)?;
    let mut index = None;
    let mut position = None;
    let mut expected_type = None;
    let mut expected_crc = None;
    let mut policy = RawPolicyArgs::default();
    let mut cursor = 1;
    while cursor < args.len() {
        let option = args[cursor].as_str();
        if policy.apply_option(option)? {
            cursor += 1;
            continue;
        }
        let value = args
            .get(cursor + 1)
            .ok_or_else(|| format!("{option} needs a value"))?;
        if policy.apply_value_option(option, value)? {
            cursor += 2;
            continue;
        }
        match option {
            "--index" => index = Some(parse_usize(value, "index")?),
            "--before" => set_move_position(
                &mut position,
                MovePosition::Before(parse_usize(value, "before index")?),
            )?,
            "--after" => set_move_position(
                &mut position,
                MovePosition::After(parse_usize(value, "after index")?),
            )?,
            "--expect-type" => expected_type = Some(parse_chunk_type(value)?),
            "--expect-crc" => expected_crc = Some(parse_u32(value, "CRC")?),
            _ => return Err(format!("unexpected argument: {option}").into()),
        }
        cursor += 2;
    }
    let index = index.ok_or("missing --index")?;
    let position = position.ok_or("missing --before or --after")?;
    let source_path = Path::new(file);
    let output = move_chunk_bytes(
        fs::read(source_path)?,
        index,
        position,
        expected_type,
        expected_crc,
        policy.selected_policy(),
        &policy.source_policies(),
    )
    .map_err(|error| {
        format!(
            "cannot move chunk {index} in `{}`: {error}",
            source_path.display()
        )
    })?;
    replace_file_atomically(source_path, &output)?;
    println!("moved chunk {} in {}", index, source_path.display());
    Ok(())
}

fn set_move_position(target: &mut Option<MovePosition>, value: MovePosition) -> Result {
    if target.is_some() {
        return Err("--before and --after are mutually exclusive".into());
    }
    *target = Some(value);
    Ok(())
}

fn set_primary_command(args: &[String]) -> Result {
    let file = args.first().ok_or_else(usage)?;
    let mut index = None;
    let mut hints = None;
    let mut expected_type = None;
    let mut expected_crc = None;
    let mut policy = RawPolicyArgs::default();
    let mut cursor = 1;
    while cursor < args.len() {
        let option = args[cursor].as_str();
        if policy.apply_option(option)? {
            cursor += 1;
            continue;
        }
        let value = args
            .get(cursor + 1)
            .ok_or_else(|| format!("{option} needs a value"))?;
        if policy.apply_value_option(option, value)? {
            cursor += 2;
            continue;
        }
        match option {
            "--index" => index = Some(parse_usize(value, "index")?),
            "--hints" => hints = Some(parse_primary_hints(value)?),
            "--expect-type" => expected_type = Some(parse_chunk_type(value)?),
            "--expect-crc" => expected_crc = Some(parse_u32(value, "CRC")?),
            _ => return Err(format!("unexpected argument: {option}").into()),
        }
        cursor += 2;
    }
    let index = index.ok_or("missing --index")?;
    let source_path = Path::new(file);
    let output = set_primary_bytes(
        fs::read(source_path)?,
        index,
        hints,
        expected_type,
        expected_crc,
        policy.selected_policy(),
        &policy.source_policies(),
    )
    .map_err(|error| {
        format!(
            "cannot set chunk {index} as primary in `{}`: {error}",
            source_path.display()
        )
    })?;
    replace_file_atomically(source_path, &output)?;
    println!(
        "selected chunk {} as primary in {}",
        index,
        source_path.display()
    );
    Ok(())
}

fn clear_primary_command(args: &[String]) -> Result {
    let file = args.first().ok_or_else(usage)?;
    let mut expected_type = None;
    let mut expected_crc = None;
    let mut policy = RawPolicyArgs::default();
    let mut cursor = 1;
    while cursor < args.len() {
        let option = args[cursor].as_str();
        if policy.apply_option(option)? {
            cursor += 1;
            continue;
        }
        let value = args
            .get(cursor + 1)
            .ok_or_else(|| format!("{option} needs a value"))?;
        if policy.apply_value_option(option, value)? {
            cursor += 2;
            continue;
        }
        match option {
            "--expect-type" => expected_type = Some(parse_chunk_type(value)?),
            "--expect-crc" => expected_crc = Some(parse_u32(value, "CRC")?),
            _ => return Err(format!("unexpected argument: {option}").into()),
        }
        cursor += 2;
    }
    let source_path = Path::new(file);
    let output = clear_primary_bytes(
        fs::read(source_path)?,
        expected_type,
        expected_crc,
        policy.selected_policy(),
        &policy.source_policies(),
    )
    .map_err(|error| {
        format!(
            "cannot clear primary in `{}`: {error}",
            source_path.display()
        )
    })?;
    replace_file_atomically(source_path, &output)?;
    println!("cleared primary in {}", source_path.display());
    Ok(())
}

fn insert_raw_bytes(
    source: Vec<u8>,
    chunk_type: ChunkType,
    flags: ChunkFlags,
    payload: Vec<u8>,
    policy: RawChunkPolicy,
    source_policies: &[SourcePolicy],
) -> std::result::Result<Vec<u8>, String> {
    let mut document = open_edit_document(source, Some(chunk_type), policy, source_policies)?;
    document
        .push_extension(
            Extension::owned(chunk_type, payload)
                .with_flags(flags)
                .with_policy(policy),
        )
        .map_err(|error| format!("edit error: {error:?}"))?;
    finish_document(document)
}

fn replace_raw_bytes(
    source: Vec<u8>,
    index: usize,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
    payload: Vec<u8>,
    policy: RawChunkPolicy,
    source_policies: &[SourcePolicy],
) -> std::result::Result<Vec<u8>, String> {
    let mut document = open_edit_document(source, expected_type, policy, source_policies)?;
    let id = guarded_document_chunk(&document, index, expected_type, expected_crc)?;
    let (chunk_type, flags) = document
        .get(id)
        .map(|chunk| (chunk.chunk_type(), chunk.flags()))
        .ok_or_else(|| "edit error: invalid chunk ID".to_owned())?;
    document
        .get_mut(id)
        .ok_or_else(|| "edit error: invalid chunk ID".to_owned())?
        .replace_extension(
            Extension::owned(chunk_type, payload)
                .with_flags(flags)
                .with_policy(policy),
        )
        .map_err(|error| format!("edit error: {error:?}"))?;
    finish_document(document)
}

fn remove_chunk_bytes(
    source: Vec<u8>,
    index: usize,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
    policy: RawChunkPolicy,
    source_policies: &[SourcePolicy],
) -> std::result::Result<Vec<u8>, String> {
    let mut document = open_edit_document(source, expected_type, policy, source_policies)?;
    let id = guarded_document_chunk(&document, index, expected_type, expected_crc)?;
    document
        .remove(id)
        .map_err(|error| format!("edit error: {error:?}"))?;
    finish_document(document)
}

fn move_chunk_bytes(
    source: Vec<u8>,
    index: usize,
    position: MovePosition,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
    policy: RawChunkPolicy,
    source_policies: &[SourcePolicy],
) -> std::result::Result<Vec<u8>, String> {
    let mut document = open_edit_document(source, expected_type, policy, source_policies)?;
    let id = guarded_document_chunk(&document, index, expected_type, expected_crc)?;
    let anchor_index = match position {
        MovePosition::Before(index) | MovePosition::After(index) => index,
    };
    let anchor = guarded_document_chunk(&document, anchor_index, None, None)?;
    let result = match position {
        MovePosition::Before(_) => document.move_before(id, anchor),
        MovePosition::After(_) => document.move_after(id, anchor),
    };
    result.map_err(|error| format!("edit error: {error:?}"))?;
    finish_document(document)
}

fn set_primary_bytes(
    source: Vec<u8>,
    index: usize,
    hints: Option<PrimaryHints>,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
    policy: RawChunkPolicy,
    source_policies: &[SourcePolicy],
) -> std::result::Result<Vec<u8>, String> {
    let mut document = open_edit_document(source, expected_type, policy, source_policies)?;
    let id = guarded_document_chunk(&document, index, expected_type, expected_crc)?;
    let result = match hints {
        Some(hints) => document.set_primary_with_hints(id, hints),
        None => document.set_primary(id),
    };
    result.map_err(|error| format!("edit error: {error:?}"))?;
    finish_document(document)
}

fn clear_primary_bytes(
    source: Vec<u8>,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
    policy: RawChunkPolicy,
    source_policies: &[SourcePolicy],
) -> std::result::Result<Vec<u8>, String> {
    let mut document = open_edit_document(source, expected_type, policy, source_policies)?;
    let primary = document
        .primary()
        .ok_or_else(|| "document has no primary chunk".to_owned())?;
    let chunk = document
        .get(primary)
        .ok_or_else(|| "primary chunk is not present".to_owned())?;
    guard_document_chunk(chunk, expected_type, expected_crc)?;
    document
        .clear_primary()
        .map_err(|error| format!("edit error: {error:?}"))?;
    finish_document(document)
}

fn open_edit_document(
    source: Vec<u8>,
    grant_type: Option<ChunkType>,
    policy: RawChunkPolicy,
    source_policies: &[SourcePolicy],
) -> std::result::Result<Document<'static>, String> {
    if grant_type.is_none() {
        if matches!(
            policy.critical_semantics,
            CriticalAssumption::AssumeCriticalUnderstood
        ) {
            return Err("--assume-critical-understood requires --expect-type".into());
        }
        if policy != RawChunkPolicy::infer() {
            return Err("raw policy options require --expect-type".into());
        }
    }
    let mut raw_policies = source_policies.to_vec();
    if let Some(chunk_type) = grant_type {
        raw_policies.push(SourcePolicy { chunk_type, policy });
    }
    let open_options = OpenOptions::host().with_source_policies(&raw_policies);
    Document::from_vec_with(source, &open_options)
        .map_err(|error| format!("container error: {error:?}"))
}

fn finish_document(document: Document<'_>) -> std::result::Result<Vec<u8>, String> {
    document
        .finish()
        .map(|bytes| bytes.into_owned())
        .map_err(|error| format!("encode error: {error:?}"))
}

fn guarded_document_chunk(
    document: &Document<'_>,
    index: usize,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
) -> std::result::Result<mirx::ChunkId, String> {
    let chunk = document.chunks().nth(index).ok_or_else(|| {
        format!(
            "index out of bounds: {index} >= {}",
            document.chunks().len()
        )
    })?;
    guard_document_chunk(chunk, expected_type, expected_crc)?;
    Ok(chunk.id())
}

fn guard_document_chunk(
    chunk: mirx::DocumentChunkRef<'_>,
    expected_type: Option<ChunkType>,
    expected_crc: Option<u32>,
) -> std::result::Result<(), String> {
    match expected_type {
        Some(expected) if chunk.chunk_type() != expected => {
            return Err(format!(
                "type mismatch: expected {}, found {}",
                type_name(expected),
                type_name(chunk.chunk_type())
            ));
        }
        _ => {}
    }
    let payload = chunk
        .payload_bytes()
        .ok_or_else(|| "chunk payload is not contiguous".to_owned())?;
    match expected_crc {
        Some(expected) if crc32(payload) != expected => {
            return Err(format!(
                "CRC mismatch: expected 0x{expected:08x}, found 0x{:08x}",
                crc32(payload)
            ));
        }
        _ => {}
    }
    Ok(())
}

fn parse_primary_hints(value: &str) -> Result<PrimaryHints> {
    let mut fields = value.split(',');
    let layout = fields.next().ok_or("missing sample layout")?;
    let width = fields.next().ok_or("missing hint width")?;
    let height = fields.next().ok_or("missing hint height")?;
    let stride = fields.next().ok_or("missing hint stride")?;
    if fields.next().is_some() {
        return Err("primary hints need sample-layout,width,height,stride".into());
    }
    Ok(PrimaryHints::new(
        mirx::image::SampleLayout::new(parse_u16(layout, "sample layout")?),
        parse_u32(width, "hint width")?,
        parse_u32(height, "hint height")?,
        parse_u32(stride, "hint stride")?,
    ))
}

fn replace_file_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    let (temporary_path, mut temporary) = create_sibling_temporary(path)?;
    let prepared = (|| {
        IoWrite::write_all(&mut temporary, bytes)?;
        temporary.sync_all()?;
        fs::set_permissions(&temporary_path, metadata.permissions())?;
        Ok::<_, io::Error>(())
    })();
    drop(temporary);
    if let Err(error) = prepared {
        let _ = fs::remove_file(&temporary_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temporary_path, path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error);
    }
    Ok(())
}

fn create_sibling_temporary(path: &Path) -> io::Result<(PathBuf, File)> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?
        .to_string_lossy();
    for attempt in 0..100u8 {
        let candidate = parent.join(format!(
            ".{file_name}.mirx-tmp-{}-{attempt}",
            std::process::id()
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot create a unique sibling temporary file",
    ))
}

fn parse_chunk_type(value: &str) -> Result<ChunkType> {
    let raw = parse_u16(value, "chunk type")?;
    ChunkType::new(raw).ok_or_else(|| "chunk type zero is reserved".into())
}

fn parse_usize(value: &str, name: &str) -> Result<usize> {
    value
        .parse::<usize>()
        .map_err(|_| format!("invalid {name}: `{value}`").into())
}

fn parse_u16(value: &str, name: &str) -> Result<u16> {
    parse_radix(value, name).and_then(|parsed| {
        u16::try_from(parsed).map_err(|_| format!("{name} out of range: `{value}`").into())
    })
}

fn parse_u32(value: &str, name: &str) -> Result<u32> {
    parse_radix(value, name).and_then(|parsed| {
        u32::try_from(parsed).map_err(|_| format!("{name} out of range: `{value}`").into())
    })
}

fn parse_radix(value: &str, name: &str) -> Result<u64> {
    let parsed = if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16)
    } else {
        value.parse::<u64>()
    };
    parsed.map_err(|_| format!("invalid {name}: `{value}`").into())
}

fn validate_bytes(bytes: &[u8], known_payloads: bool) -> std::result::Result<String, String> {
    let options = ReadOptions::new().with_payload_limits(&PayloadLimits::HOST);
    let reader = Reader::open_with(bytes, &options)
        .map_err(|error| format!("container error: {error:?}"))?;
    let mut report = String::new();
    for finding in reader.compliance_findings() {
        writeln!(report, "warning: {finding:?}").unwrap();
    }
    if known_payloads {
        reader
            .validate_known_payloads(&PayloadLimits::HOST)
            .map_err(format_payload_validation_error)?;
        writeln!(report, "valid container and known payloads").unwrap();
    } else {
        writeln!(report, "valid container").unwrap();
    }
    Ok(report)
}

fn format_payload_validation_error(error: PayloadValidationError) -> String {
    match error.location() {
        PayloadLocation::Chunk {
            index,
            chunk_type,
            payload_offset,
        } => format!(
            "known payload error at chunk index={} type={} offset={}: {:?}",
            index,
            type_name(chunk_type),
            payload_offset,
            error.failure(),
        ),
        _ => format!(
            "known payload error at unknown location: {:?}",
            error.failure()
        ),
    }
}

fn inspect_bytes(bytes: &[u8]) -> std::result::Result<String, String> {
    let options = ReadOptions::new()
        .with_payload_limits(&PayloadLimits::HOST)
        .with_trailing_bytes(TrailingBytesPolicy::Preserve);
    let reader = Reader::open_with(bytes, &options).map_err(|error| format!("{error:?}"))?;
    let mut report = String::new();
    writeln!(
        report,
        "layout={} logical_size={} trailing_size={}",
        layout_name(reader.layout()),
        reader.logical_len(),
        reader.trailing_bytes().len(),
    )
    .unwrap();

    let hints = reader.primary_hints();
    match reader.layout() {
        Layout::Flat => writeln!(
            report,
            "primary=flat sample_layout=0x{:04x} width={} height={} stride={}",
            hints.sample_layout().raw(),
            hints.width(),
            hints.height(),
            hints.stride(),
        )
        .unwrap(),
        Layout::Chunk => match reader.primary() {
            Some(primary) => writeln!(
                report,
                "primary=index:{} type:{} sample_layout=0x{:04x} width={} height={} stride={}",
                primary.index(),
                type_name(primary.chunk_type()),
                hints.sample_layout().raw(),
                hints.width(),
                hints.height(),
                hints.stride(),
            )
            .unwrap(),
            None => writeln!(
                report,
                "primary=none sample_layout=0x{:04x} width={} height={} stride={}",
                hints.sample_layout().raw(),
                hints.width(),
                hints.height(),
                hints.stride(),
            )
            .unwrap(),
        },
    }

    let chunks = reader.chunks();
    writeln!(report, "chunks={}", chunks.len()).unwrap();
    let mut occurrences = BTreeMap::<u16, usize>::new();
    for chunk in chunks {
        let raw_type = chunk.chunk_type().raw();
        let occurrence = occurrences.entry(raw_type).or_default();
        writeln!(
            report,
            "index={} type={} occurrence={} flags=0x{:04x} size={} crc32=0x{:08x}",
            chunk.index(),
            type_name(chunk.chunk_type()),
            *occurrence,
            chunk.flags().bits(),
            chunk.payload().len(),
            crc32(chunk.payload()),
        )
        .unwrap();
        *occurrence += 1;
    }
    Ok(report)
}

const fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::Flat => "flat",
        Layout::Chunk => "chunk",
    }
}

fn type_name(chunk_type: ChunkType) -> String {
    let label = match chunk_type {
        ChunkType::IMAGE => "IMAGE",
        ChunkType::FRAMES => "FRAMES",
        ChunkType::VECTOR => "VECTOR",
        ChunkType::FONT => "FONT",
        ChunkType::META => "META",
        ChunkType::PALETTE => "PALETTE",
        _ => "CUSTOM",
    };
    format!("0x{:04x}({label})", chunk_type.raw())
}

#[cfg(test)]
#[path = "../tests/unit/mirx.rs"]
mod tests;
