# miril

Shared `syn` + `xrune` DSL frontend and normalized intermediate language (IL) for **mirui**.

Parses `ui!`, `style!`, `#[model]`, `#[compose]`, `#[system]`, `#[timer]`, `#[view]`, `#[component]`, `#[animate]`, `#[event]`, `#[install]`, `#[paint]`, `#[preview]`, and `#[niche]` declarations without depending on `proc_macro`, and runs HIR lowering, name resolution, `ApiCatalog`-driven type inference, and THIR lowering so ahead-of-time proc-macros (`mirui-macros`) and the dynamic bytecode compiler (`mircc`) share identical syntax, validation, and diagnostics.
