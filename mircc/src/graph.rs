//! Multi-file module graph loader (`rs <-> rs`) consuming `miril`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use miril::compose::ComposeFnIr;
use miril::model::{ModelImplIr, ModelStructIr};
use miril::module::{
    AnimateFnIr, ComponentStructIr, EventFnIr, InstallFnIr, ModuleIr, SystemFnIr, TimerFnIr,
    parse_module_items,
};
use miril::niche::NicheDeclIr;
use syn::{File, Item, ItemConst, ItemEnum, ItemFn, ItemStruct, ItemUse};

use crate::error::CompileError;
use crate::subset::check_file_subset;

/// Merged module graph ready for bytecode lowering.
#[derive(Default)]
pub struct ProgramIr {
    pub root_name: String,
    pub files: Vec<String>,
    pub uses: Vec<ItemUse>,
    pub consts: Vec<(String, ItemConst)>,
    pub enums: Vec<(String, ItemEnum)>,
    /// Component declarations and their source module paths.
    pub components: Vec<(String, ComponentStructIr)>,
    pub plain_structs: Vec<(String, ItemStruct)>,
    /// Types with a module-event `impl Event`, with their module paths.
    pub event_impls: Vec<(String, String)>,
    pub plain_impls: Vec<(String, syn::ItemImpl)>,
    pub traits: Vec<(String, syn::ItemTrait)>,
    pub models: Vec<ModelStructIr>,
    pub model_impls: Vec<ModelImplIr>,
    pub composes: Vec<(String, ComposeFnIr)>,
    pub niches: Vec<(String, NicheDeclIr)>,
    pub animates: Vec<(String, AnimateFnIr)>,
    pub systems: Vec<(String, SystemFnIr)>,
    pub timers: Vec<(String, TimerFnIr)>,
    pub events: Vec<(String, EventFnIr)>,
    pub installs: Vec<(String, InstallFnIr)>,
    pub helper_fns: Vec<(String, ItemFn)>,
    /// The first number type outside the role lowering's 32-bit model
    /// (see [`check_file_subset`]); only the typed pipeline accepts it.
    pub wide_number: Option<crate::subset::WideNumber>,
}

impl ProgramIr {
    fn absorb(&mut self, prefix: &str, ir: ModuleIr) {
        self.uses.extend(ir.uses);
        for c in ir.consts {
            self.consts.push((prefix.to_string(), c));
        }
        for e in ir.enums {
            self.enums.push((prefix.to_string(), e));
        }
        self.components.extend(
            ir.components
                .into_iter()
                .map(|component| (prefix.to_string(), component)),
        );
        for name in ir.event_impls {
            self.event_impls.push((prefix.to_string(), name));
        }
        for s in ir.plain_structs {
            self.plain_structs.push((prefix.to_string(), s));
        }
        for i in ir.plain_impls {
            self.plain_impls.push((prefix.to_string(), i));
        }
        for t in ir.traits {
            self.traits.push((prefix.to_string(), t));
        }
        self.models.extend(ir.models);
        self.model_impls.extend(ir.model_impls);
        for niche in ir.niches {
            self.niches.push((prefix.to_string(), niche));
        }
        for c in ir.composes {
            self.composes.push((prefix.to_string(), c));
        }
        self.systems.extend(
            ir.systems
                .into_iter()
                .map(|system| (prefix.to_string(), system)),
        );
        self.animates.extend(
            ir.animates
                .into_iter()
                .map(|animation| (prefix.to_string(), animation)),
        );
        for t in ir.timers {
            self.timers.push((prefix.to_string(), t));
        }
        self.events.extend(
            ir.events
                .into_iter()
                .map(|event| (prefix.to_string(), event)),
        );
        self.installs.extend(
            ir.installs
                .into_iter()
                .map(|install| (prefix.to_string(), install)),
        );
        for f in ir.helper_fns {
            self.helper_fns.push((prefix.to_string(), f));
        }
    }
}

/// Load a single in-memory source string (with optional inline `mod sub { ... }` blocks).
/// Parse a module file without the items a build without `--test` does
/// not compile (`#[cfg(test)]`).
fn parse_source(source: &str, file_name: &str) -> Result<File, CompileError> {
    let mut parsed: File =
        syn::parse_str(source).map_err(|err| parse_error(file_name.to_string(), &err))?;
    miril::hir::cfg::strip(&mut parsed);
    Ok(parsed)
}

pub fn load_program_str(root_name: &str, source: &str) -> Result<ProgramIr, CompileError> {
    let mut program = ProgramIr {
        root_name: root_name.to_string(),
        ..Default::default()
    };
    let file_name = format!("{root_name}.rs");
    let parsed = parse_source(source, &file_name)?;
    let number = check_file_subset(&file_name, &parsed)?;
    program.wide_number = program.wide_number.take().or(number);
    program.files.push(file_name);
    absorb_items_with_inline_mods(&mut program, "", &parsed.items)?;
    Ok(program)
}

/// Load an in-memory multi-file module map (`"sub.rs" -> source`) for testing and WASM compilation.
pub fn load_program_virtual(
    root_name: &str,
    root_source: &str,
    submodules: &BTreeMap<String, String>,
) -> Result<ProgramIr, CompileError> {
    let mut program = ProgramIr {
        root_name: root_name.to_string(),
        ..Default::default()
    };
    let mut visited = BTreeSet::new();
    load_virtual_recursive(
        &mut program,
        "",
        &format!("{root_name}.rs"),
        root_source,
        submodules,
        &mut visited,
    )?;
    Ok(program)
}

fn parse_error(file: String, error: &syn::Error) -> CompileError {
    CompileError::Parse {
        file,
        message: error.to_string(),
    }
    .at(error.span(), "")
}

fn load_virtual_recursive(
    program: &mut ProgramIr,
    prefix: &str,
    file_name: &str,
    source: &str,
    submodules: &BTreeMap<String, String>,
    visited: &mut BTreeSet<String>,
) -> Result<(), CompileError> {
    if !visited.insert(file_name.to_string()) {
        return Ok(());
    }
    let parsed = parse_source(source, file_name)?;
    let number = check_file_subset(file_name, &parsed)?;
    program.wide_number = program.wide_number.take().or(number);
    program.files.push(file_name.to_string());

    let ir = parse_module_items(&parsed.items)
        .map_err(|err| parse_error(file_name.to_string(), &err))?;
    program.absorb(prefix, ir);

    for item in &parsed.items {
        let Item::Mod(item_mod) = item else {
            continue;
        };
        let sub_name = item_mod.ident.to_string();
        let next_prefix = if prefix.is_empty() {
            sub_name.clone()
        } else {
            format!("{prefix}::{sub_name}")
        };
        if let Some((_, inline_items)) = &item_mod.content {
            absorb_items_with_inline_mods(program, &next_prefix, inline_items)?;
        } else {
            let key_flat = format!("{sub_name}.rs");
            let key_nested = format!("{sub_name}/mod.rs");
            let found = submodules
                .get(&key_flat)
                .map(|s| (key_flat.clone(), s))
                .or_else(|| submodules.get(&key_nested).map(|s| (key_nested.clone(), s)));
            let Some((sub_file, sub_src)) = found else {
                return Err(CompileError::Io {
                    path: key_flat,
                    message: format!("virtual submodule `{sub_name}` not found"),
                });
            };
            load_virtual_recursive(
                program,
                &next_prefix,
                &sub_file,
                sub_src,
                submodules,
                visited,
            )?;
        }
    }
    Ok(())
}

/// Load a root `.rs` file from disk and recursively resolve external `mod sub;` files.
pub fn load_program_file(root_path: &Path) -> Result<ProgramIr, CompileError> {
    let root_name = root_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module")
        .to_string();
    let mut program = ProgramIr {
        root_name,
        ..Default::default()
    };
    let mut visited = BTreeSet::new();
    load_file_recursive(&mut program, "", root_path, None, &mut visited)?;
    Ok(program)
}

/// Like [`load_program_file`], with the root's text given instead of read:
/// `mod sub;` files still load from disk next to `root_path`.
pub fn load_program_text(root_path: &Path, root_text: &str) -> Result<ProgramIr, CompileError> {
    let root_name = root_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module")
        .to_string();
    let mut program = ProgramIr {
        root_name,
        ..Default::default()
    };
    let mut visited = BTreeSet::new();
    load_file_recursive(&mut program, "", root_path, Some(root_text), &mut visited)?;
    Ok(program)
}

fn load_file_recursive(
    program: &mut ProgramIr,
    prefix: &str,
    path: &Path,
    text: Option<&str>,
    visited: &mut BTreeSet<PathBuf>,
) -> Result<(), CompileError> {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(canonical) {
        return Ok(());
    }
    let file_display = path.display().to_string();
    let source = match text {
        Some(text) => text.to_string(),
        None => std::fs::read_to_string(path).map_err(|err| CompileError::Io {
            path: file_display.clone(),
            message: err.to_string(),
        })?,
    };
    let parsed = parse_source(&source, &file_display)?;
    let number = check_file_subset(&file_display, &parsed)?;
    program.wide_number = program.wide_number.take().or(number);
    program.files.push(file_display.clone());

    let ir =
        parse_module_items(&parsed.items).map_err(|err| parse_error(file_display.clone(), &err))?;
    program.absorb(prefix, ir);

    let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let sibling_dir = if stem == "mod" || stem == "lib" || stem == "main" {
        parent_dir.to_path_buf()
    } else {
        parent_dir.join(stem)
    };

    for item in &parsed.items {
        let Item::Mod(item_mod) = item else {
            continue;
        };
        let sub_name = item_mod.ident.to_string();
        let next_prefix = if prefix.is_empty() {
            sub_name.clone()
        } else {
            format!("{prefix}::{sub_name}")
        };
        if let Some((_, inline_items)) = &item_mod.content {
            absorb_items_with_inline_mods(program, &next_prefix, inline_items)?;
        } else {
            let candidates = [
                sibling_dir.join(format!("{sub_name}.rs")),
                sibling_dir.join(&sub_name).join("mod.rs"),
                parent_dir.join(format!("{sub_name}.rs")),
                parent_dir.join(&sub_name).join("mod.rs"),
            ];
            let found = candidates.into_iter().find(|p| p.exists());
            let Some(sub_path) = found else {
                return Err(CompileError::Io {
                    path: sibling_dir
                        .join(format!("{sub_name}.rs"))
                        .display()
                        .to_string(),
                    message: format!("submodule file for `mod {sub_name};` not found"),
                });
            };
            load_file_recursive(program, &next_prefix, &sub_path, None, visited)?;
        }
    }
    Ok(())
}

fn absorb_items_with_inline_mods(
    program: &mut ProgramIr,
    prefix: &str,
    items: &[Item],
) -> Result<(), CompileError> {
    let ir =
        parse_module_items(items).map_err(|err| parse_error(program.root_name.clone(), &err))?;
    program.absorb(prefix, ir);
    for item in items {
        if let Item::Mod(item_mod) = item
            && let Some((_, inner)) = &item_mod.content
        {
            let sub_name = item_mod.ident.to_string();
            let next_prefix = if prefix.is_empty() {
                sub_name
            } else {
                format!("{prefix}::{sub_name}")
            };
            absorb_items_with_inline_mods(program, &next_prefix, inner)?;
        }
    }
    Ok(())
}
