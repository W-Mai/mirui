# 主题色板与国际化 {#theming-i18n}

内置与自定义控件将语义颜色角色（`ColorToken`）与交互状态叠加（`WidgetState`）分离，并通过静态翻译表（`I18n` + `Locale`）管理多语言文本。运行期切换主题或语言时仅标记受影响节点重绘，无需重建组件树。

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 250" role="img" aria-label="主题与国际化解析流程">
  <defs>
    <linearGradient id="ti-left" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ef8a68"/><stop offset="1" stop-color="#ce422b"/></linearGradient>
    <linearGradient id="ti-right" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2479c4"/><stop offset="1" stop-color="#00a38c"/></linearGradient>
  </defs>
  <rect x="1" y="1" width="1118" height="248" rx="22" fill="var(--vp-c-bg-soft)" stroke="var(--vp-c-divider)"/>
  <text x="32" y="38" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600" letter-spacing="1.2">THEMING &amp; LOCALIZATION</text>
  <text x="32" y="64" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="20" font-weight="700">运行期实时换肤与零堆分配多语言切换</text>
  <rect x="32" y="90" width="504" height="126" rx="14" fill="url(#ti-left)"/>
  <text x="50" y="120" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">THEME CHANNEL</text>
  <text x="50" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">Theme · ColorToken · WidgetState</text>
  <text x="50" y="170" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">ThemedColor 解析语义令牌并自动叠加 Hovered / Pressed / Error / Disabled</text>
  <text x="50" y="192" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11">app.set_theme("ocean") · app.edit_theme(|t| ...) · commands.set_theme(...)</text>
  <rect x="564" y="90" width="524" height="126" rx="14" fill="url(#ti-right)"/>
  <text x="582" y="120" fill="#d9fff6" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">I18N CHANNEL</text>
  <text x="582" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">I18n · Locale · i18n_dirty_system</text>
  <text x="582" y="170" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">静态 (Locale, key, value) 切片，缺键回退 EnUs 并由 Signal 驱动更新</text>
  <text x="582" y="192" fill="#e5fbff" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11">i18n.set_locale(Locale::ZhCn) → 标记全部 Localized Text 为 Dirty</text>
</svg>

## 语义色板与 `ColorToken` {#color-tokens}

`Theme::light()` 与 `Theme::dark()` 都是普通的可编辑色板。控件字段接受 `ThemedColor`（既可传 `ColorToken` 语义角色，也可直接传字面量 `Color::rgb(...)`），在绘制时按当前生效的 `Theme` 解析：

```rust,ignore
use mirui::prelude::*;

let ocean = Theme::dark()
    .with_info(ThemeInfo::new("ocean", "Ocean", "低眩光青色调色板"))
    .with(ColorToken::Primary, Color::rgb(72, 214, 200))
    .with(ColorToken::custom("accent.live"), Color::rgb(120, 240, 216));

app.register_theme(ocean);
app.set_theme("ocean").unwrap();

// 原地微调令牌并触发单次重绘：
app.edit_theme(|theme| {
    theme.set(ColorToken::Primary, Color::rgb(96, 230, 214));
});
```

未绑定的 `ColorToken::Custom(...)` 会回退为高亮品红（`rgb(255, 0, 255)`），便于在开发期一眼发现漏配。在事件回调与系统中通过 `res!(Theme)` / `res!(ThemeCatalog)` 只读访问，并通过 `commands.set_theme(...)` 延迟切换主题。

## `WidgetState` 自动状态叠加 {#widget-states}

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
