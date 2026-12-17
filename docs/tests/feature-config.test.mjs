import { describe, expect, test } from 'bun:test';
import { generate, supported, TARGETS } from '../.vitepress/theme/feature-config.mjs';

const options = {
  version: 'dev',
  selected: ['persistence', 'audio', 'perf', 'sync'],
  log: 'log-max-level-warn',
  preset: 'auto',
  affine: true,
};
const target = id => TARGETS.find(t => t.id === id);

describe('app setup snippets', () => {
  for (const t of TARGETS) {
    test(t.id, () => {
      const { toml, rust, preset } = generate(t, options);
      const small = ['esp32c3', 'nuttx'].includes(t.id);
      expect(preset).toBe(small ? 'mcu_standard' : 'desktop');
      expect(rust).toContain('App::builder(surface)');
      expect(rust).toContain(`.with_config(AppConfig::${preset}())`);
      expect(rust.indexOf('.build();')).toBeLessThan(rust.indexOf('app.with_default_systems();'));
      expect(rust).toContain('PersistencePlugin::new(storage)');
      expect(rust).toContain('AudioPlugin::new(');
      expect(rust).toContain('FpsSummaryPlugin::new(120)');
      expect(rust.includes('SwRendererFactory::affine()')).toBe(!t.factory);
      if (t.factory) expect(rust).toContain(t.factory);
      if (t.run) expect(rust).toContain(`app\n}).${t.run};`);
      else expect(rust).toContain(t.surface);
      const dep = Bun.TOML.parse(toml).dependencies.mirui;
      expect(dep.git).toBe('https://github.com/W-Mai/mirui.git');
      expect(dep['default-features']).toBe(false);
      expect(dep.features).toContain(t.audioFeature);
      for (const flag of t.baseFeatures) expect(dep.features).toContain(flag);
      expect(dep.features.includes('sync')).toBe(t.id !== 'esp32c3');
    });
  }

  test('a preset override leaves the backend and enabled features unchanged', () => {
    const gpu = target('wgpu');
    const explicit = generate(gpu, { ...options, version: '0.75.3', preset: 'mcu_standard' });
    const automatic = generate(gpu, { ...options, version: '0.75.3' });
    expect(explicit.toml).toEqual(automatic.toml);
    expect(Bun.TOML.parse(explicit.toml).dependencies.mirui.version).toBe('0.75');
    expect(explicit.rust).toEqual(automatic.rust.replace('::desktop()', '::mcu_standard()'));
    expect(generate(target('sdl'), options).command).toContain('--define backend=sdl');
  });

  test('the board avoids pointer atomics and std bridges even after changing targets', () => {
    const board = target('esp32c3');
    for (const id of ['log-bridge', 'tracing-bridge', 'sync']) expect(supported(board, id)).toBe(false);
    const cfg = generate(board, { ...options, log: 'log-bridge', affine: false });
    expect(cfg.log).toBe('log-max-level-warn');
    expect(cfg.toml).not.toContain('bridge');
    expect(cfg.rust).toContain('FramebufSurface::with_format');
    expect(cfg.rust).not.toContain('.with_factory(');
    expect(cfg.rust).not.toContain('.autosave(');
    expect(cfg.rust).not.toContain('StdInstantClockPlugin');
  });

  test('perf installs a std clock without persistence, log bridges wire sinks, and log-off omits default sinks', () => {
    const perfOnly = generate(target('sdl'), { ...options, selected: ['perf'], log: 'default' });
    expect(perfOnly.rust).toContain('StdInstantClockPlugin');
    expect(perfOnly.rust).toContain('FpsSummaryPlugin::new(120)');

    const logBridge = generate(target('wgpu'), { ...options, selected: [], log: 'log-bridge' });
    expect(logBridge.rust).toContain('app.with_log(mirui::core::log::sinks::LogBridge::new());');
    expect(logBridge.toml).not.toContain('log-stderr');

    const tracingBridge = generate(target('wgpu'), { ...options, selected: [], log: 'tracing-bridge' });
    expect(tracingBridge.rust).toContain('app.with_log(mirui::core::log::sinks::TracingBridge::new());');

    const logOff = generate(target('sdl'), { ...options, selected: [], log: 'log-max-level-off' });
    expect(logOff.toml).not.toContain('log-stderr');

    const wasmCfg = generate(target('wasm'), { ...options, selected: [], log: 'default' });
    expect(wasmCfg.toml).not.toContain('log-web-console');

    const nuttxCfg = generate(target('nuttx'), { ...options, selected: [], log: 'default' });
    expect(nuttxCfg.toml).not.toContain('log-nuttx-syslog');
  });
});
