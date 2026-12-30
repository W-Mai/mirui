mod aot_diag;
mod bridge;
mod direct;
mod watch;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mircc::live::{LiveCommand, LiveIo, LiveSession, execute_with_session};
use mirui_live::device::ModulePinStore;
use mirui_live::wire::{DEFAULT_MAX_FRAME, LinkError, LiveLink, StatusCode};
use mirui_schema::api::{
    ApiDescription, FieldDesc, FieldFlags, ModelDesc, ModelFlags, ModuleDesc, TyRef,
};
use mirvm::native::{DynamicNativeHandler, NativeCx, Trap};

#[derive(Default)]
pub(super) struct SharedPipe {
    a_to_b: VecDeque<Vec<u8>>,
    b_to_a: VecDeque<Vec<u8>>,
}

#[derive(Clone)]
pub(super) struct PipeEnd {
    pub(super) pipe: Arc<Mutex<SharedPipe>>,
    pub(super) is_host: bool,
}

impl LiveLink for PipeEnd {
    type Error = std::io::Error;

    fn max_frame_bytes(&self) -> usize {
        DEFAULT_MAX_FRAME
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>> {
        let mut p = self.pipe.lock().unwrap();
        if self.is_host {
            p.a_to_b.push_back(frame.to_vec());
        } else {
            p.b_to_a.push_back(frame.to_vec());
        }
        Ok(())
    }

    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>> {
        let mut p = self.pipe.lock().unwrap();
        let next = if self.is_host {
            p.b_to_a.pop_front()
        } else {
            p.a_to_b.pop_front()
        };
        let Some(frame) = next else {
            return Ok(None);
        };
        if frame.len() > buf.len() {
            return Err(LinkError::FrameTooLarge);
        }
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(Some(&buf[..frame.len()]))
    }
}

#[derive(Clone, Default)]
pub(super) struct MemPinStore(pub(super) Arc<Mutex<Option<Vec<u8>>>>);

impl ModulePinStore for MemPinStore {
    fn save_pinned(&mut self, mirx_bytes: &[u8]) -> Result<(), StatusCode> {
        *self.0.lock().unwrap() = Some(mirx_bytes.to_vec());
        Ok(())
    }

    fn load_pinned(&mut self) -> Result<Option<Vec<u8>>, StatusCode> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn clear_pinned(&mut self) -> Result<(), StatusCode> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

pub(super) struct DemoExtHandler;

impl DynamicNativeHandler for DemoExtHandler {
    fn call(
        &mut self,
        _local_id: u16,
        _cx: &mut NativeCx<'_>,
        _args: &[mirvm::Val],
        _out: &mut [mirvm::Val],
    ) -> Result<(), Trap> {
        Ok(())
    }
}

static DEMO_FIELDS: [FieldDesc; 1] = [FieldDesc {
    name: "level",
    ty: TyRef::U8,
    flags: FieldFlags::OBSERVED,
}];
static DEMO_MODELS: [ModelDesc; 1] = [ModelDesc {
    name: "DemoExtState",
    generics: &[],
    fields: &DEMO_FIELDS,
    methods: &[],
    constructors: &[],
    prepared: &[],
    flags: ModelFlags::HOST_SINGLETON,
}];
static DEMO_MODULES: [ModuleDesc; 1] = [ModuleDesc {
    path: "",
    consts: &[],
    fns: &[],
}];
const DEMO_API_UNHASHED: ApiDescription = ApiDescription {
    namespace: "demo_ext",
    mount: "",
    version: 1,
    fingerprint: 0,
    types: &[],
    impls: &[],
    modules: &DEMO_MODULES,
    aliases: &[],
    type_aliases: &[],
    traits: &[],
    widgets: &[],
    components: &[],
    models: &DEMO_MODELS,
    resources: &[],
    commands: &[],
    common_props: &[],
    events: &[],
    composes: &[],
};
const DEMO_FP: u64 = mirui_schema::api::description_fingerprint(&DEMO_API_UNHASHED);
pub(super) static DEMO_API_DESC: ApiDescription = ApiDescription {
    fingerprint: DEMO_FP,
    ..DEMO_API_UNHASHED
};

pub(super) fn run_cmd(
    cmd: &LiveCommand,
    session: &mut dyn LiveSession,
    cache_root: &Path,
    as_json: bool,
) -> (String, String) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    {
        let mut io_ctx = LiveIo {
            out: &mut out,
            err: &mut err,
        };
        execute_with_session(
            cmd,
            session,
            cache_root,
            Duration::from_secs(4),
            as_json,
            &mut io_ctx,
        )
        .unwrap_or_else(|e| panic!("command {cmd:?} failed: {e}"));
    }
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}
