//! `mircc`: dual-mode Rust subset compiler and typed `.bind.rs` generator for mirui.
//!
//! Consumes `miril` + `mirui-schema`, enforces the V1 subset denylist,
//! compiles single-file or multi-file (`rs <-> rs`) Rust modules into verified
//! `MRVM` bytecode, and emits typed `<name>.bind.rs` Rust bindings.
//!
//! Configure a reusable [`Compiler`] once and invoke any terminal method (`compile_str`,
//! `compile_file`, `compile_sources`, `check_str`, `check_file`) repeatedly:
//! ```ignore
//! let cc = mircc::Compiler::new().with_extension(&MY_EXT);
//! let panel = cc.compile_file("panel.rs")?;
//! let badge = cc.compile_str(BADGE_SRC)?;
//! ```
//!
//! Packaging `MRVM` bytecode (alone or with co-packaged `mirx` assets) into a
//! `.mirx` container is handled separately by [`mirvm::ModulePackage`].

pub mod bindgen;
pub mod codegen;
#[doc(hidden)]
mod const_native;
pub mod error;
pub mod graph;
pub mod layout;
pub mod lower;
pub mod new_pipeline;
#[cfg(feature = "pack")]
pub mod pack;
pub mod subset;

use std::collections::BTreeMap;
use std::path::Path;

use mirui_schema::extension::ExtensionSchema;

pub use error::CompileError;
pub use lower::CompiledSummary;

/// Output of compiling a Rust module with [`Compiler`].
#[derive(Debug)]
pub struct CompileOutput {
    /// Verified `MRVM` bytecode ready to load directly or package via [`mirvm::ModulePackage`].
    pub mrvm_bytes: Vec<u8>,
    /// Generated typed `<name>.bind.rs` Rust binding source.
    pub bind_rs: String,
    /// Structural summary of compiled models, composes, functions, and blueprints.
    pub summary: CompiledSummary,
}

/// Reusable, chainable compiler configuration for mirui dynamic Rust modules.
#[derive(Clone, Debug, Default)]
pub struct Compiler {
    module_name: Option<String>,
    extensions: Vec<&'static ExtensionSchema>,
    native_apis: Vec<&'static mirui_schema::api::ApiDescription>,
    new_pipeline: bool,
}

impl Compiler {
    /// Create a compiler with default settings (no explicit module name override or extensions).
    pub fn new() -> Self {
        Self::default()
    }

    /// Override the module namespace written into the compiled `MRVM` header.
    pub fn with_module_name(mut self, name: impl Into<String>) -> Self {
        self.module_name = Some(name.into());
        self
    }

    /// Register one host plugin [`ExtensionSchema`] enabling custom widget, prop, and event lowering.
    pub fn with_extension(mut self, extension: &'static ExtensionSchema) -> Self {
        self.extensions.push(extension);
        self
    }

    /// Make a native API description (`mirui`, an extension, or a host
    /// crate) visible to name resolution and type inference.
    pub fn with_api(mut self, api: &'static mirui_schema::api::ApiDescription) -> Self {
        self.native_apis.push(api);
        self
    }

    /// Load a description file written from the same `'static` description
    /// (`mircc --extension <file>`).
    pub fn with_api_file(self, path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        let api = mirui_schema::api::wire::decode(&bytes)
            .map_err(|err| format!("invalid API description {}: {err:?}", path.display()))?;
        Ok(self.with_api(api))
    }

    /// The native API descriptions registered on this compiler.
    pub fn api_catalog(&self) -> mirui_schema::api::SliceCatalog<'_> {
        mirui_schema::api::SliceCatalog(&self.native_apis)
    }

    /// Compile plain functions and const / static items through the typed
    /// front end and slot-model code generator, inside the same module;
    /// its diagnostics then gate compilation.
    #[doc(hidden)]
    pub fn with_new_pipeline(mut self) -> Self {
        self.new_pipeline = true;
        self
    }

    /// Run only the typed front end and return every diagnostic.
    #[doc(hidden)]
    pub fn check_new_pipeline_file(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<miril::infer::FrontendOutput, CompileError> {
        let apis = new_pipeline::catalog_apis(&self.native_apis);
        new_pipeline::check(&new_pipeline::Input::File(path.as_ref()), &apis)
    }

    /// Register multiple host plugin [`ExtensionSchema`] descriptors.
    pub fn with_extensions<I>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = &'static ExtensionSchema>,
    {
        self.extensions.extend(extensions);
        self
    }

    /// Compile a single in-memory Rust module string into verified `MRVM` bytecode + `.bind.rs`.
    pub fn compile_str(&self, source: &str) -> Result<CompileOutput, CompileError> {
        let name = self.module_name.as_deref().unwrap_or("module");
        let program = graph::load_program_str(name, source)?;
        let empty = BTreeMap::new();
        self.finish_compile(
            &program,
            new_pipeline::Input::Virtual {
                root: source,
                submodules: &empty,
            },
        )
    }

    /// Compile a root `.rs` file (resolving `mod sub;` files on disk) into `MRVM` + `.bind.rs`.
    pub fn compile_file(&self, path: impl AsRef<Path>) -> Result<CompileOutput, CompileError> {
        let mut program = graph::load_program_file(path.as_ref())?;
        if let Some(name) = &self.module_name {
            program.root_name = name.clone();
        }
        self.finish_compile(&program, new_pipeline::Input::File(path.as_ref()))
    }

    /// Compile an in-memory multi-file module graph (`rs <-> rs`) into `MRVM` + `.bind.rs`.
    pub fn compile_sources(
        &self,
        root_source: &str,
        submodules: &BTreeMap<String, String>,
    ) -> Result<CompileOutput, CompileError> {
        let name = self.module_name.as_deref().unwrap_or("module");
        let program = graph::load_program_virtual(name, root_source, submodules)?;
        self.finish_compile(
            &program,
            new_pipeline::Input::Virtual {
                root: root_source,
                submodules,
            },
        )
    }

    /// Parse, verify subset compliance, and check a source string without writing files.
    pub fn check_str(&self, source: &str) -> Result<CompiledSummary, CompileError> {
        let out = self.compile_str(source)?;
        Ok(out.summary)
    }

    /// Parse, verify subset compliance, and check a root `.rs` file (and its submodules).
    pub fn check_file(&self, path: impl AsRef<Path>) -> Result<CompiledSummary, CompileError> {
        let out = self.compile_file(path)?;
        Ok(out.summary)
    }

    /// Check a root whose text is given (for example a crate root reduced to
    /// its `mod` declarations); `mod sub;` files load from disk next to `path`.
    pub fn check_root_text(
        &self,
        path: impl AsRef<Path>,
        text: &str,
    ) -> Result<CompiledSummary, CompileError> {
        let path = path.as_ref();
        let program = graph::load_program_text(path, text)?;
        let out = self.finish_compile(&program, new_pipeline::Input::Text { path, text })?;
        Ok(out.summary)
    }

    fn finish_compile(
        &self,
        program: &graph::ProgramIr,
        input: new_pipeline::Input<'_>,
    ) -> Result<CompileOutput, CompileError> {
        let lowered = if self.new_pipeline {
            let apis = new_pipeline::catalog_apis(&self.native_apis);
            let typed = new_pipeline::program(&input, &apis)?;
            lower::lower_program_typed(
                program,
                &self.extensions,
                lower::Typed {
                    program: &typed,
                    apis: &apis,
                },
            )?
        } else {
            lower::lower_program_with_extensions(program, &self.extensions)?
        };
        let bind_rs = bindgen::generate_bind_rs(&lowered.summary);
        Ok(CompileOutput {
            mrvm_bytes: lowered.mrvm_bytes,
            bind_rs,
            summary: lowered.summary,
        })
    }
}
