//! `state` subcommand: list, watch, or mutate mirrored device model fields,
//! enriching output with human-readable `Model.field` names when `Caps::MODEL_SCHEMA`
//! is advertised (e.g. AOT `#[model(inspect)]` models).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mirui_live::host::ModelSchemaEntry;
use mirui_live::wire::Caps;
use serde_json::{Value, json};

use super::LiveIo;
use super::parse::{parse_duration_secs, parse_state_target};
use crate::live::args::{StateAction, StateArgs};
use crate::live::session::{LiveSession, LiveStreamEvent, ModelFieldEvent};

struct SchemaIndex {
    by_slot_field: HashMap<(u32, u16), (String, String)>,
    by_name: HashMap<(String, String), (u32, u16, u8)>,
}

impl SchemaIndex {
    fn from_entries(entries: Vec<ModelSchemaEntry>) -> Self {
        let mut by_slot_field = HashMap::new();
        let mut by_name = HashMap::new();
        for model in entries {
            for (idx, field) in model.fields.into_iter().enumerate() {
                let field_idx = idx as u16;
                by_slot_field.insert(
                    (model.slot, field_idx),
                    (model.name.clone(), field.name.clone()),
                );
                by_name.insert(
                    (
                        model.name.to_ascii_lowercase(),
                        field.name.to_ascii_lowercase(),
                    ),
                    (model.slot, field_idx, field.kind),
                );
            }
        }
        Self {
            by_slot_field,
            by_name,
        }
    }

    fn fetch(session: &mut dyn LiveSession, timeout: Duration) -> Self {
        if !session.device_info().caps.contains(Caps::MODEL_SCHEMA) {
            return Self {
                by_slot_field: HashMap::new(),
                by_name: HashMap::new(),
            };
        }
        let entries = session.query_model_schema(timeout).unwrap_or_default();
        Self::from_entries(entries)
    }

    fn label(&self, slot: u32, field_idx: u16) -> Option<String> {
        self.by_slot_field
            .get(&(slot, field_idx))
            .map(|(m, f)| format!("{m}.{f}"))
    }

    fn resolve_target(&self, raw: &str) -> Result<(u32, u16, Option<&'static str>), String> {
        if let Ok((slot, field_idx)) = parse_state_target(raw) {
            return Ok((slot, field_idx, None));
        }
        if let Some((model, field)) = raw.split_once('.') {
            let key = (
                model.trim().to_ascii_lowercase(),
                field.trim().to_ascii_lowercase(),
            );
            if let Some(&(slot, field_idx, kind_u8)) = self.by_name.get(&key) {
                let kind_hint = match kind_u8 {
                    1 => Some("bool"),
                    2 => Some("i32"),
                    3 => Some("fixed"),
                    4 => Some("str"),
                    _ => None,
                };
                return Ok((slot, field_idx, kind_hint));
            }
        }
        Err(format!(
            "unknown state target `{raw}` (expected `<slot>.<field_idx>` or `<Model>.<field>`)"
        ))
    }
}

fn field_to_json(f: &ModelFieldEvent, schema: &SchemaIndex) -> Value {
    match schema.label(f.slot, f.field_idx) {
        Some(name) => json!({
            "name": name,
            "slot": f.slot,
            "field_idx": f.field_idx,
            "kind": f.kind,
            "value": f.value,
        }),
        None => json!({
            "slot": f.slot,
            "field_idx": f.field_idx,
            "kind": f.kind,
            "value": f.value,
        }),
    }
}

pub(crate) fn collect_state_json(
    session: &mut dyn LiveSession,
    timeout: Duration,
) -> Result<Value, String> {
    let schema = SchemaIndex::fetch(session, timeout);
    let fields = session.query_models(timeout)?;
    let items: Vec<Value> = fields.iter().map(|f| field_to_json(f, &schema)).collect();
    Ok(Value::Array(items))
}

fn write_field_line(
    io_ctx: &mut LiveIo<'_>,
    f: &ModelFieldEvent,
    schema: &SchemaIndex,
    as_json: bool,
) -> Result<(), String> {
    if as_json {
        writeln!(io_ctx.out, "{}", field_to_json(f, schema)).map_err(|e| e.to_string())?;
    } else if let Some(name) = schema.label(f.slot, f.field_idx) {
        writeln!(
            io_ctx.out,
            "{name} [{}.{}] ({}) = {}",
            f.slot, f.field_idx, f.kind, f.value
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            io_ctx.out,
            "{}.{} ({}) = {}",
            f.slot, f.field_idx, f.kind, f.value
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &StateArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let schema = SchemaIndex::fetch(session, timeout);

    if let Some(StateAction::Set {
        target,
        value,
        kind,
    }) = &args.action
    {
        let (slot, field_idx, schema_kind) = schema.resolve_target(target)?;
        let eff_kind = if kind.trim().is_empty() {
            schema_kind.unwrap_or("")
        } else {
            kind.as_str()
        };
        session.set_model_field(slot, field_idx, value, eff_kind)?;
        let name = schema.label(slot, field_idx);
        if as_json {
            writeln!(
                io_ctx.out,
                "{}",
                json!({
                    "ok": true,
                    "name": name,
                    "slot": slot,
                    "field_idx": field_idx,
                    "value": value,
                })
            )
            .map_err(|e| e.to_string())?;
        } else if let Some(name) = name {
            writeln!(io_ctx.out, "set {name} ({slot}.{field_idx}) = {value}")
                .map_err(|e| e.to_string())?;
        } else {
            writeln!(io_ctx.out, "set {slot}.{field_idx} = {value}").map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let fields = session.query_models(timeout)?;
    if as_json && !args.watch {
        let items: Vec<Value> = fields.iter().map(|f| field_to_json(f, &schema)).collect();
        writeln!(
            io_ctx.out,
            "{}",
            serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    for f in &fields {
        write_field_line(io_ctx, f, &schema, as_json)?;
    }

    if args.watch {
        let start = Instant::now();
        let limit = parse_duration_secs(args.duration)?;
        let mut batch = Vec::new();
        loop {
            if let Some(d) = limit
                && start.elapsed() >= d
            {
                break;
            }
            let wait = limit
                .map(|d| {
                    d.saturating_sub(start.elapsed())
                        .min(Duration::from_millis(100))
                })
                .unwrap_or(Duration::from_millis(100));
            batch.clear();
            session.poll_events(wait, &mut batch)?;
            for ev in batch.drain(..) {
                if let LiveStreamEvent::ModelDelta(f) = ev {
                    write_field_line(io_ctx, &f, &schema, as_json)?;
                    let _ = io_ctx.out.flush();
                }
            }
        }
    }
    Ok(())
}
