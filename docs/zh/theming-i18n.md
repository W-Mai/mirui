# 主题色板与国际化 {#theming-i18n}

内置与自定义控件将语义颜色角色（`ColorToken`）与交互状态叠加（`WidgetState`）分离，并通过静态翻译表（`I18n` + `Locale`）管理多语言文本。运行期切换主题或语言时仅标记受影响节点重绘，无需重建组件树。

<MiruiSnippet recipe="theme-i18n" label="主题与多语言实时切换" file="recipes.rs" height="220px">

<template #exercise>

点击 `Switch theme` 通过 `commands.set_theme(...)` 在 `Light`、`Dark` 与 `Warm` 色板间切换；点击右侧主按钮通过 `t!(...)` 在 `en-US`、`fr-FR` 与 `de-DE` 间实时切换文本。运行期构造的主题通过 `ThemeInfo::from_owned(id, name, description)` 传入自有字符串,`set_theme` 与 `ThemeCatalog::get` 接受自有或借用的字符串 id。

</template>

</MiruiSnippet>

<ArchFlow kind="theming-i18n-layers" />

## 语义色板与 `ColorToken` {#color-tokens}

内置色板覆盖桌面、移动、嵌入式与终端显示设备，且全部是普通的可编辑 `Theme` 值：

- **`Theme::dark()`**（默认）与 **`Theme::light()`**：内置全彩色板（默认以 `"dark"` 与 `"light"` 注册在 `ThemeCatalog` 中）。
- **`Theme::ansi16()`**（ID `"ansi16"`）：标准 16 色 VGA/ANSI 色板，与 TUI ANSI-16 色彩量化表完全对齐，零量化漂移，适用于基础终端与 4-bit 屏幕。
- **`Theme::monochrome()`**（ID `"monochrome"`）：高对比度黑白单色色板，面向 1-bit OLED、电子墨水屏与遵循 `NO_COLOR` 的终端。

控件字段接受 `ThemedColor`（既可传 `ColorToken` 语义角色——`Primary`/`OnPrimary`、`Secondary`/`OnSecondary`、`Tertiary`/`OnTertiary`、`Surface`/`OnSurface`、`SurfaceVariant`/`OnSurfaceVariant`、`Success`、`Error`、`Outline`、`Shadow`、用于键盘焦点环与活跃指示的 **`Focus`**，或 `ColorToken::custom(...)`——也可直接传字面量 `Color::rgb(...)`），在绘制时按当前生效的 `Theme` 解析：

```rust,ignore
use mirui::prelude::*;

let ocean = Theme::dark()
    .with_info(ThemeInfo::new("ocean", "Ocean", "低眩光青色调色板"))
    .with(ColorToken::Primary, Color::rgb(72, 214, 200))
    .with(ColorToken::Focus, Color::rgb(120, 232, 224))
    .with(ColorToken::custom("accent.live"), Color::rgb(120, 240, 216));

app.register_theme(ocean);
app.register_theme(Theme::ansi16());
app.register_theme(Theme::monochrome());
app.set_theme("ocean").unwrap();

// 原地微调令牌并触发单次重绘：
app.edit_theme(|theme| {
    theme.set(ColorToken::Primary, Color::rgb(96, 230, 214));
});
```

未绑定的 `ColorToken::custom(...)` 会回退为高亮品红（`rgb(255, 0, 255)`），便于在开发期一眼发现漏配。在事件回调与系统中通过 `res!(Theme)` / `res!(ThemeCatalog)` 只读访问，并通过 `commands.set_theme(...)` 延迟切换主题。

## `WidgetState` 自动状态叠加 {#widget-states}

<ThemeTokenStudio />

`ThemedColor::resolve_in(theme, state)` 统一路由交互态叠加规则，单个控件无需重复维护各状态的配色表：

| `WidgetState` | 自动叠加规则 |
| --- | --- |
| `Enabled` | 保持基础语义色或字面量色不变 |
| `Hovered` | 在基础色上混合 8% 的 `OnSurface` |
| `Pressed` | 在基础色上混合 12% 的 `OnSurface` |
| `Error` | 在基础色上混合 16% 的 `Error` |
| `Disabled` | 文本/图标向 `Surface` 混合至 38%，容器角色混合至 12% |

## 静态翻译表与运行期 `Locale` {#i18n-locale}

`I18n` 内部持有一个响应式 `Signal<Locale>` 以及静态切片 `&'static [(Locale, &'static str, &'static str)]`。当前语言缺键时自动回退到 `Locale::EnUs`：

```rust,ignore
use mirui::core::i18n::{I18n, Locale, Translation};

static STRINGS: &[Translation] = &[
    (Locale::EnUs, "action.start", "Start"),
    (Locale::ZhCn, "action.start", "开始"),
];

app.add_resource(I18n::new(Locale::EnUs).with_translations(STRINGS));
```

- 调用 `i18n.set_locale(Locale::ZhCn)` 会更新语言信号并由 `i18n_dirty_system` 将所有 `Localized` `Text` 节点标为 `Dirty`，下一帧立即按新文案重排与重绘。
- 若非文本属性（如单位格式或布局宽度）也随语言变化，可在 `${...}` 响应式表达式内调用 `i18n.observe_locale()` 建立订阅。
- 可用 `Locale::from_tag(tag)` 解析浏览器或系统传入的 `"zh-CN"`、`"en-US"` 等语言标签。
