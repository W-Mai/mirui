use crate::app::plugin::{Plugin, PluginContext};
use crate::ui::StyleSheetPlugin;

impl Plugin for StyleSheetPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        self.install(app.world);
    }
}
