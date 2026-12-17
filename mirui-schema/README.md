# mirui-schema

Zero-dependency `#![no_std]` schema registry for **mirui**.

Provides the single source of truth for widget IDs, style fields, property IDs, event IDs, semantic color token keys, native API descriptors (`api`, `ApiCatalog`, `api::wire`, `CallPolicy`), and the deterministic ABI fingerprint shared across `mirui`, `mirui-macros`, `miril`, `mirvm`, and `mircc`.

Wire codes of shared enums and tables live here too: `api`, `binding`, `layout`, `state`, `input`, `system`, `ecs`, `enchant`, `text`, `ease`, `render::CompositeMode`, `anim::PlayMode`, `font::BuiltinFontToken`, `icon::IconId`, `key::PhysicalKey`, and `color::ColorTokenId`. Each declaration order is the encoding. `cargo xtask schema check` compares the native declarations against these tables.
