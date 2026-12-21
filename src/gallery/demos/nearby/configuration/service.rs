use super::schema::*;
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;

pub(crate) type Control = Rc<RefCell<Service>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scenario {
    #[default]
    Success,
    Conflict,
    WriteFailure,
    ReadFailure,
}

impl Scenario {
    pub const ALL: [Self; 4] = [
        Self::Success,
        Self::Conflict,
        Self::WriteFailure,
        Self::ReadFailure,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Success => "Save succeeds",
            Self::Conflict => "External change",
            Self::WriteFailure => "Write fails",
            Self::ReadFailure => "Read fails",
        }
    }
}

#[derive(Default)]
pub(crate) struct Service {
    documents: Vec<(u32, Document)>,
    key: u32,
    epoch: u64,
    revision: u64,
    view: Option<View>,
    pending: Option<(u16, Request)>,
    scenario: Scenario,
    open_saves: bool,
    entry_slot: Option<u16>,
    auto_index: bool,
}

impl Service {
    pub fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }

    pub fn scenario(&self) -> Scenario {
        self.scenario
    }

    pub fn set_scenario(&mut self, scenario: Scenario) {
        self.scenario = scenario;
    }

    pub fn open(&mut self, key: u32, title: String, platform: &str) {
        self.entry_slot = None;
        self.auto_index = false;
        if !self.documents.iter().any(|(id, _)| *id == key) {
            if self.documents.is_empty() {
                self.documents.reserve_exact(8);
            }
            if self.documents.len() == 8 {
                crate::warn!("Nearby simulated configuration inventory is full");
                return;
            }
            self.documents.push((key, example(key, title, platform)));
        }
        self.key = key;
        self.epoch = self.epoch.wrapping_add(1);
        self.view = Some(View {
            epoch: self.epoch,
            ..View::default()
        });
        self.pending = Some((180, Request::Reload { epoch: self.epoch }));
    }

    pub fn reference(&mut self) {
        self.entry_slot = None;
        self.auto_index = false;
        self.view = Some(super::fixture());
        self.epoch = self.view.as_ref().unwrap().epoch;
        self.pending = None;
    }

    pub fn slot_reference(&mut self, entry: Option<u16>, auto_index: bool) {
        assert!(entry.is_none_or(|slot| slot <= 999));
        self.scenario = Scenario::Success;
        self.open(0, "超级炸弹人5".into(), "snes");
        self.entry_slot = entry;
        self.auto_index = auto_index;
        let document = &mut self
            .documents
            .iter_mut()
            .find(|(key, _)| *key == 0)
            .unwrap()
            .1;
        let slot = document
            .fields
            .iter_mut()
            .find(|field| field.id == Id::Slot)
            .unwrap();
        slot.values = core::array::from_fn(|_| Value::Number(3));
        document.saves = paths(document, Scope::Game, &[], entry, auto_index);
        self.tick(180);
    }

    pub fn take_open_saves(&mut self) -> bool {
        core::mem::take(&mut self.open_saves)
    }
    pub fn close(&mut self) {
        self.open_saves = false;
        self.pending = None;
        self.view = None;
    }

    pub fn submit(&mut self, request: &Request) -> bool {
        let Some(view) = &mut self.view else {
            return false;
        };
        if request.epoch() != view.epoch {
            return false;
        }
        if matches!(request, Request::Close { .. }) {
            self.close();
            return true;
        }
        if matches!(request, Request::OpenSaves { .. }) {
            if view.saving || self.pending.is_some() {
                return false;
            }
            self.open_saves = true;
            return true;
        }
        if view.saving {
            return false;
        }
        view.error.clear();
        if matches!(request, Request::Save { .. }) {
            view.saving = true;
        }
        self.pending = Some((180, request.clone()));
        true
    }

    pub fn tick(&mut self, delta: u16) -> bool {
        let Some((remaining, _)) = &mut self.pending else {
            return false;
        };
        *remaining = remaining.saturating_sub(delta);
        if *remaining != 0 {
            return false;
        }
        let (_, request) = self.pending.take().unwrap();
        let Some(view) = &mut self.view else {
            return false;
        };
        if request.epoch() != view.epoch {
            return false;
        }
        let Some((_, document)) = self.documents.iter_mut().find(|(key, _)| *key == self.key)
        else {
            return false;
        };
        match request {
            Request::Reload { .. } => {
                view.error.clear();
                view.saving = false;
                view.load = if self.scenario == Scenario::ReadFailure {
                    Load::Failed {
                        message: "模拟读取失败，按 X 重试".into(),
                    }
                } else {
                    document.saves =
                        paths(document, Scope::Game, &[], self.entry_slot, self.auto_index);
                    Load::Ready {
                        document: document.clone(),
                    }
                };
                view.projection = None;
            }
            Request::Preview {
                revision,
                scope,
                changes,
                ..
            }
            | Request::Save {
                revision,
                scope,
                changes,
                ..
            } => {
                let saving = view.saving;
                view.saving = false;
                if saving && self.scenario == Scenario::Conflict {
                    self.revision = self.revision.wrapping_add(1);
                    document.revision = format!("{:064x}", self.revision);
                }
                if revision != document.revision {
                    view.error = "配置文件已变更，请重新读取".into();
                } else if saving && self.scenario == Scenario::WriteFailure {
                    view.error = "模拟保存失败，草稿已保留".into();
                } else if changes.iter().any(|change| {
                    document
                        .fields
                        .iter()
                        .find(|field| field.id == change.id)
                        .is_none_or(|field| {
                            field.targets[scope.index()].is_empty()
                                || change
                                    .value
                                    .as_ref()
                                    .is_some_and(|value| !field.accepts(value))
                        })
                }) {
                    view.error = "设置项或范围无效".into();
                } else if saving {
                    for change in changes {
                        let field = document
                            .fields
                            .iter_mut()
                            .find(|field| field.id == change.id)
                            .unwrap();
                        let index = scope.index();
                        field.values[index] = change
                            .value
                            .unwrap_or_else(|| field.inherited[index].clone());
                        field.origins[index] = if field.values[index] == field.inherited[index] {
                            "继承值".into()
                        } else {
                            field.targets[index].clone()
                        };
                    }
                    self.revision = self.revision.wrapping_add(1);
                    document.revision = format!("{:064x}", self.revision);
                    view.saved = view.saved.wrapping_add(1);
                    document.saves =
                        paths(document, Scope::Game, &[], self.entry_slot, self.auto_index);
                    view.load = Load::Ready {
                        document: document.clone(),
                    };
                    view.projection = None;
                } else {
                    view.projection = Some(Projection {
                        scope,
                        facts: paths(document, scope, &changes, self.entry_slot, self.auto_index),
                        changes,
                    });
                }
            }
            Request::Close { .. } | Request::OpenSaves { .. } => unreachable!(),
        }
        true
    }
}

fn example(key: u32, title: String, platform: &str) -> Document {
    let Load::Ready { mut document } = super::fixture().load else {
        unreachable!()
    };
    document.key = format!("{key:064x}");
    document.title = title;
    document.platform = platform.into();
    document.core = match platform {
        "nes" => "FCEUmm",
        "snes" => "Snes9x",
        "gb" => "Gambatte",
        "megadrive" => "Genesis Plus GX",
        "psx" => "PCSX ReARMed",
        _ => "FBNeo",
    }
    .into();
    document.revision = format!("{:064x}", 0);
    document
        .fields
        .retain(|field| !matches!(field.id, Id::Option(_)));
    for field in &mut document.fields {
        field.targets = targets(&document.core, &document.title, "cfg");
        field.origins = core::array::from_fn(|_| "前端默认值".into());
    }
    let boolean = document.fields[0].choices.clone();
    let mut add = |id, section, label: &str, choices: Vec<Choice>, extension| {
        let initial = choices[0].value.clone();
        document.fields.push(Field {
            id,
            section,
            label: label.into(),
            values: core::array::from_fn(|_| initial.clone()),
            inherited: core::array::from_fn(|_| initial.clone()),
            choices,
            origins: core::array::from_fn(|_| "前端默认值".into()),
            targets: targets(&document.core, &document.title, extension),
        });
    };
    let texts = |values: &[&str]| {
        values
            .iter()
            .map(|text| Choice {
                value: Value::Text((*text).into()),
                label: (*text).into(),
            })
            .collect()
    };
    add(
        Id::Aspect,
        Section::Video,
        "画面比例",
        texts(&["核心默认", "4:3", "16:9", "全屏"]),
        "cfg",
    );
    add(
        Id::Option("region".into()),
        Section::Core,
        "区域",
        texts(&["自动", "日本", "美国", "欧洲"]),
        "opt",
    );
    add(
        Id::Option("sprites".into()),
        Section::Core,
        "移除精灵数量限制",
        boolean.clone(),
        "opt",
    );
    for (button, label) in ["A 按键", "B 按键", "X 按键", "Y 按键"]
        .into_iter()
        .enumerate()
    {
        add(
            Id::Button(button as u8),
            Section::Input,
            label,
            texts(&["A", "B", "X", "Y", "L", "R"]),
            "rmp",
        );
    }
    add(
        Id::Slot,
        Section::Saves,
        "配置槽位",
        (0..10)
            .map(|value| Choice {
                value: Value::Number(value),
                label: format!("槽位 {value}"),
            })
            .collect(),
        "cfg",
    );
    for (id, label) in [
        (Id::SaveByCore, "按核心保存 SRAM"),
        (Id::StateByCore, "按核心保存即时存档"),
        (Id::SaveInContent, "在游戏目录保存 SRAM"),
        (Id::StateInContent, "在游戏目录保存即时存档"),
    ] {
        add(id, Section::Saves, label, boolean.clone(), "cfg");
    }
    document.fields.push(Field {
        id: Id::Option("netplay_mode".into()),
        section: Section::Core,
        label: "运行模式".into(),
        choices: vec![Choice {
            value: Value::Text("单机".into()),
            label: "单机".into(),
        }],
        values: core::array::from_fn(|_| Value::Text("单机".into())),
        inherited: core::array::from_fn(|_| Value::Text("单机".into())),
        origins: core::array::from_fn(|_| "单机运行模式".into()),
        targets: core::array::from_fn(|_| String::new()),
    });
    document.saves = paths(&document, Scope::Game, &[], None, false);
    document.sources = vec![Fact::new(
        "说明",
        "本 Demo 仅模拟设置和写入，不读取或修改系统文件",
    )];
    document
}

fn paths(
    document: &Document,
    scope: Scope,
    changes: &[Change],
    entry: Option<u16>,
    auto_index: bool,
) -> Vec<Fact> {
    let value = |id: Id| {
        document
            .fields
            .iter()
            .find(|field| field.id == id)
            .map(|field| {
                changes.iter().find(|change| change.id == id).map_or(
                    &field.values[scope.index()],
                    |change| {
                        change
                            .value
                            .as_ref()
                            .unwrap_or(&field.inherited[scope.index()])
                    },
                )
            })
    };
    let path = |extension, by_core, in_content| {
        let base = if value(in_content) == Some(&Value::Bool(true)) {
            format!("/roms/{}", document.platform)
        } else {
            "/saves".into()
        };
        let directory = if value(by_core) == Some(&Value::Bool(true)) {
            format!("{base}/{}", document.core)
        } else {
            base
        };
        let file = format!("{directory}/{}.{extension}", document.title);
        (directory, file)
    };
    let (_, sram) = path("srm", Id::SaveByCore, Id::SaveInContent);
    let (directory, state) = path("state", Id::StateByCore, Id::StateInContent);
    let configured = match value(Id::Slot) {
        Some(Value::Number(slot)) => *slot,
        _ => 0,
    };
    let automatic = entry.is_none() && auto_index;
    let startup = entry.unwrap_or(0);
    let state = if automatic {
        "前端自动编号".into()
    } else if startup == 0 {
        state
    } else {
        format!("{state}{startup}")
    };
    vec![
        Fact::new("SRAM 文件", sram),
        Fact::new("配置槽位", format!("槽位 {configured}")),
        Fact::new(
            "显式载入槽位",
            entry.map_or_else(|| "—".into(), |slot| format!("槽位 {slot}")),
        ),
        Fact::new(
            "启动后槽位",
            if automatic {
                "前端自动编号".into()
            } else {
                format!("槽位 {startup}")
            },
        ),
        Fact::new("即时存档", state),
        Fact::new("即时存档目录", directory),
    ]
}

fn targets(core: &str, title: &str, extension: &str) -> [String; 3] {
    [
        format!("/home/ark/.config/retroarch/config/{core}/{title}.{extension}"),
        format!("/home/ark/.config/retroarch/config/{core}/{core}.{extension}"),
        format!("/home/ark/.config/retroarch/retroarch.{extension}"),
    ]
}

#[cfg(test)]
#[path = "../../../../../tests/unit/gallery/demos/nearby/configuration/service.rs"]
mod tests;
