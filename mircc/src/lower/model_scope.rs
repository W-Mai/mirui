//! `model!` parameters must name a type that is in scope, as in native code.

use std::collections::BTreeSet;

use miril::compose::{ComposeParamIr, ComposeParamKind};
use syn::spanned::Spanned;
use syn::{Type, UseTree};

use crate::error::CompileError;
use crate::graph::ProgramIr;

/// Names brought in by `use`, which may be models of the host application.
#[derive(Default)]
struct Imports {
    names: BTreeSet<String>,
    /// A glob outside the framework can import any name.
    open: bool,
}

impl Imports {
    fn add(&mut self, tree: &UseTree, root: Option<&syn::Ident>) {
        match tree {
            UseTree::Path(path) => self.add(&path.tree, root.or(Some(&path.ident))),
            UseTree::Name(name) => {
                self.names.insert(name.ident.to_string());
            }
            UseTree::Rename(rename) => {
                self.names.insert(rename.rename.to_string());
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.add(item, root);
                }
            }
            UseTree::Glob(_) => {
                self.open |= root.is_none_or(|root| {
                    !["mirui", "core", "alloc", "std"].iter().any(|c| root == c)
                });
            }
        }
    }
}

pub(super) fn check_models(program: &ProgramIr) -> Result<(), CompileError> {
    let mut imports = Imports::default();
    for item in &program.uses {
        imports.add(&item.tree, None);
    }
    let models: BTreeSet<String> = program.models.iter().map(|m| m.name.to_string()).collect();
    // A declared type that is not a model cannot name a host model either.
    let other: BTreeSet<String> = program
        .enums
        .iter()
        .map(|(_, item)| item.ident.to_string())
        .chain(
            program
                .plain_structs
                .iter()
                .map(|(_, item)| item.ident.to_string()),
        )
        .chain(
            program
                .components
                .iter()
                .map(|(_, item)| item.name.to_string()),
        )
        .collect();

    let check = |module: &str, params: &[ComposeParamIr]| {
        for param in params {
            let (ComposeParamKind::ModelRead(ty) | ComposeParamKind::ModelOptional(ty)) =
                &param.kind
            else {
                continue;
            };
            let Type::Path(path) = ty else {
                continue;
            };
            // A qualified path names a host item that only `rustc` can resolve.
            let Some(name) = path.path.get_ident().map(ToString::to_string) else {
                continue;
            };
            let detail = if models.contains(&name) {
                continue;
            } else if other.contains(&name) {
                format!("`{name}` is not a `#[model]`")
            } else if imports.open || imports.names.contains(&name) {
                continue;
            } else {
                format!("undefined model `{name}`; a host model is imported with `use`")
            };
            return Err(CompileError::Unsupported { detail }.at(ty.span(), module));
        }
        Ok(())
    };

    for (module, item) in &program.composes {
        check(module, &item.params)?;
    }
    for (module, item) in &program.systems {
        check(module, &item.params)?;
    }
    for (module, item) in &program.timers {
        check(module, &item.params)?;
    }
    for (module, item) in &program.events {
        check(module, &item.params)?;
    }
    for (module, item) in &program.installs {
        check(module, &item.params)?;
    }
    for (module, item) in &program.animates {
        check(module, &item.params)?;
    }
    Ok(())
}
