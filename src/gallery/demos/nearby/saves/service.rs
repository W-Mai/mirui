use super::schema::*;
use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::cell::RefCell;

pub(crate) type Control = Rc<RefCell<Service>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scenario {
    #[default]
    Success,
    ReadFailure,
    WriteFailure,
    Conflict,
    Empty,
    ActiveRoom,
}
impl Scenario {
    pub const ALL: [Self; 6] = [
        Self::Success,
        Self::ReadFailure,
        Self::WriteFailure,
        Self::Conflict,
        Self::Empty,
        Self::ActiveRoom,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Success => "Save succeeds",
            Self::ReadFailure => "Read fails",
            Self::WriteFailure => "Write fails",
            Self::Conflict => "Record changed",
            Self::Empty => "No save files",
            Self::ActiveRoom => "Room in use",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    key: String,
    path: String,
    title: String,
    kind: Kind,
    slot: Option<i32>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct BackupOrigin {
    backup_key: String,
    target: Target,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Inventory {
    key: u32,
    document: Document,
    backups: Vec<BackupOrigin>,
}
impl Inventory {
    fn new(key: u32, mut document: Document) -> Self {
        document
            .records
            .reserve(48_usize.saturating_sub(document.records.len()));
        Self {
            key,
            document,
            backups: Vec::new(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Service {
    documents: Vec<Inventory>,
    key: u32,
    epoch: u64,
    revision: u64,
    view: Option<View>,
    pending: Option<(u16, Request)>,
    close_after: bool,
    scenario: Scenario,
}
impl Service {
    pub fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }
    pub fn scenario(&self) -> Scenario {
        self.scenario
    }
    pub fn set_scenario(&mut self, value: Scenario) {
        self.scenario = value;
        let active = value == Scenario::ActiveRoom;
        if let Some(inventory) = self
            .documents
            .iter_mut()
            .find(|entry| entry.key == self.key)
        {
            inventory.document.room_active = active;
        }
        if let Some(document) = self.view.as_mut().and_then(|view| view.document.as_mut()) {
            document.room_active = active;
        }
    }

    pub fn open(&mut self, key: u32, title: String, room_active: bool) {
        if !self.documents.iter().any(|entry| entry.key == key) {
            if self.documents.len() == 8 {
                return;
            }
            if self.documents.is_empty() {
                self.documents.reserve_exact(8);
            }
            let mut document = super::fixture().document.unwrap();
            document.title = title;
            for (index, record) in document.records.iter_mut().enumerate() {
                if index % 3 == 0 && record.kind == Kind::State {
                    record.thumbnail = "nearby_save_preview".into();
                    record.thumbnail_size = (48, 32);
                }
            }
            self.documents.push(Inventory::new(key, document));
        }
        self.key = key;
        self.epoch = self.epoch.wrapping_add(1);
        self.close_after = false;
        self.documents
            .iter_mut()
            .find(|entry| entry.key == key)
            .unwrap()
            .document
            .room_active = room_active || self.scenario == Scenario::ActiveRoom;
        self.view = Some(View {
            epoch: self.epoch,
            busy: true,
            ..Default::default()
        });
        self.pending = Some((180, Request::Reload { epoch: self.epoch }));
    }
    pub fn reference(&mut self) {
        self.close();
        let view = super::fixture();
        self.key = 0;
        self.documents.clear();
        self.documents
            .push(Inventory::new(0, view.document.as_ref().unwrap().clone()));
        self.epoch = view.epoch;
        self.view = Some(view);
    }
    pub fn close(&mut self) {
        self.view = None;
        self.pending = None;
        self.close_after = false;
    }
    pub fn submit(&mut self, request: &Request) -> bool {
        let Some(view) = self.view.as_mut() else {
            return false;
        };
        if request.epoch() != view.epoch || !request.valid() {
            return false;
        }
        if matches!(request, Request::Close { .. }) {
            if self.pending.is_some() {
                self.close_after = true;
            } else {
                self.close();
            }
            return true;
        }
        if self.pending.is_some() {
            return false;
        }
        view.busy = true;
        view.error.clear();
        view.notice.clear();
        self.pending = Some((220, request.clone()));
        true
    }
    pub fn tick(&mut self, delta: u16) -> bool {
        let Some((remaining, _)) = self.pending.as_mut() else {
            return false;
        };
        *remaining = remaining.saturating_sub(delta);
        if *remaining != 0 {
            return false;
        }
        let (_, request) = self.pending.take().unwrap();
        let Some(view) = self.view.as_mut() else {
            return false;
        };
        if view.epoch != request.epoch() {
            return false;
        }
        view.busy = false;
        view.completed = view.completed.wrapping_add(1);
        let Some(inventory) = self
            .documents
            .iter_mut()
            .find(|entry| entry.key == self.key)
        else {
            return false;
        };
        match request {
            Request::Reload { .. } if self.scenario == Scenario::ReadFailure => {
                view.error = "模拟读取失败，请重新读取".into();
            }
            Request::Reload { .. } => {
                let mut current = inventory.document.clone();
                if self.scenario == Scenario::Empty {
                    current.records.clear();
                }
                view.document = Some(current);
                view.error.clear();
            }
            Request::Manage {
                key,
                revision,
                operation,
                tab,
                ..
            } => {
                if inventory.document.room_active {
                    view.error = "退出房间后可管理单机存档".into();
                } else if self.scenario == Scenario::WriteFailure {
                    view.error = "模拟操作失败，原存档已保留".into();
                } else if self.scenario == Scenario::Conflict {
                    view.error = "存档已变更，请重新读取".into();
                } else if let Some(index) =
                    inventory.document.records.iter().position(|r| r.key == key)
                {
                    if inventory.document.records[index].revision != revision
                        || !inventory.document.records[index].can(operation)
                    {
                        view.error = "存档已变更或操作不可用".into();
                    } else {
                        let result = operate(inventory, index, operation, &mut self.revision);
                        match result {
                            Ok(()) => {
                                view.document = Some(inventory.document.clone());
                                view.notice = match operation {
                                    Operation::Backup => "已创建模拟备份",
                                    Operation::Delete => "已备份并删除模拟存档",
                                    Operation::Restore => "已恢复模拟备份",
                                    Operation::Load => "模拟载入成功",
                                    Operation::Start => "模拟启动成功",
                                }
                                .into();
                                view.return_key = key;
                                view.return_tab = tab;
                            }
                            Err(message) => view.error = message.into(),
                        }
                    }
                } else {
                    view.error = "存档已不存在".into();
                }
            }
            Request::Start { .. } => {
                if inventory.document.room_active {
                    view.error = "退出房间后可开始单机游戏".into();
                } else {
                    view.notice = "模拟启动成功".into();
                }
            }
            Request::Close { .. } => {}
        }
        if self.close_after {
            self.close();
        }
        true
    }
}

fn backup(inventory: &mut Inventory, index: usize, revision: &mut u64) -> Result<(), &'static str> {
    if inventory.document.records.len() >= 48 {
        return Err("模拟存档容量已满，原记录已保留");
    }
    if inventory.backups.is_empty() {
        inventory.backups.reserve_exact(48);
    }
    let mut record = inventory.document.records[index].clone();
    let target = Target {
        key: record.key.clone(),
        path: record.path.clone(),
        title: record.title.clone(),
        kind: record.kind,
        slot: record.slot,
    };
    *revision = revision.wrapping_add(1);
    record.kind = Kind::Backup;
    record.key = format!("backup-{revision}");
    record.path = format!("/demo/backups/{}.bak", record.key);
    record.title = format!("{} 备份", record.title);
    record.revision = format!("{revision:064x}");
    inventory.backups.push(BackupOrigin {
        backup_key: record.key.clone(),
        target,
    });
    inventory.document.records.push(record);
    Ok(())
}
fn operate(
    inventory: &mut Inventory,
    index: usize,
    operation: Operation,
    revision: &mut u64,
) -> Result<(), &'static str> {
    match operation {
        Operation::Backup => backup(inventory, index, revision)?,
        Operation::Delete => {
            if inventory.document.records[index].kind != Kind::Backup {
                backup(inventory, index, revision)?;
            }
            let key = &inventory.document.records[index].key;
            inventory.backups.retain(|origin| origin.backup_key != *key);
            inventory.document.records.remove(index);
        }
        Operation::Restore => {
            let source = inventory.document.records[index].clone();
            let original = inventory
                .backups
                .iter()
                .find(|origin| origin.backup_key == source.key)
                .map(|origin| origin.target.clone())
                .ok_or("备份信息不可用")?;
            let target = inventory
                .document
                .records
                .iter()
                .position(|r| r.kind == original.kind && r.slot == original.slot);
            if let Some(target) = target {
                if inventory.document.records[target].key != original.key
                    || inventory.document.records[target].path != original.path
                {
                    return Err("存档已变更，请重新读取");
                }
                backup(inventory, target, revision)?;
            } else if inventory.document.records.len() >= 48 {
                return Err("模拟存档容量已满，原记录已保留");
            }
            *revision = revision.wrapping_add(1);
            let restored = Record {
                key: original.key,
                path: original.path,
                title: original.title,
                kind: original.kind,
                slot: original.slot,
                revision: format!("{revision:064x}"),
                ..source
            };
            if let Some(target) = target {
                inventory.document.records[target] = restored;
            } else {
                inventory.document.records.push(restored);
            }
        }
        Operation::Load => {
            if let Some(sram) = inventory
                .document
                .records
                .iter()
                .position(|r| r.kind == Kind::Sram)
            {
                backup(inventory, sram, revision)?;
            }
        }
        Operation::Start => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../../tests/unit/gallery/demos/nearby/saves/service.rs"]
mod tests;
