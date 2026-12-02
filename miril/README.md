# miril

Shared `syn` + `xrune` DSL frontend and normalized intermediate language (IL) for **mirui**.

Parses `ui!`, `style!`, `#[model]`, `#[compose]`, and `#[timer]` declarations without depending on `proc_macro`, so both ahead-of-time proc-macros (`mirui-macros`) and the dynamic bytecode compiler (`mircc`) share identical syntax, validation, and diagnostics.
