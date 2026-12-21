use super::*;
use crate::core::cache::HasSize;
use crate::core::resource::probe::HasProbe;
use alloc::string::{String, ToString};

#[derive(Clone, Debug, PartialEq)]
struct Img {
    data: String,
    w: u16,
    h: u16,
}

impl HasSize for Img {
    fn cache_size(&self) -> usize {
        self.data.len()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ImgMeta {
    w: u16,
    h: u16,
}

impl HasSize for ImgMeta {
    fn cache_size(&self) -> usize {
        1
    }
}

impl HasProbe for Img {
    type Meta = ImgMeta;
    fn extract_meta(&self) -> ImgMeta {
        ImgMeta {
            w: self.w,
            h: self.h,
        }
    }
}

#[test]
fn closure_loader_returns_ok() {
    let loader = |token: &str| -> Result<Img, LoadError> {
        if token == "logo" {
            Ok(Img {
                data: "bytes".to_string(),
                w: 16,
                h: 16,
            })
        } else {
            Err(LoadError::NotMine)
        }
    };
    let mut read = super::super::load_context::ExactRead::default();
    let mut budget = super::super::load_context::LoadBudget {
        steps: 4,
        bytes: 16,
    };
    let mut cx = LoadContext::new(
        "logo",
        core::task::Waker::noop(),
        None,
        &mut read,
        &mut budget,
    );
    assert_eq!(
        loader
            .poll_load(&mut (), &mut cx)
            .map(|result| result.map(|i| (i.w, i.h))),
        Poll::Ready(Ok((16, 16)))
    );
    let mut cx = LoadContext::new(
        "other",
        core::task::Waker::noop(),
        None,
        &mut read,
        &mut budget,
    );
    assert_eq!(
        loader.poll_load(&mut (), &mut cx),
        Poll::Ready(Err(LoadError::NotMine))
    );
}

#[test]
fn explicit_probe_avoids_full_load() {
    struct ProbeAware;
    impl Loader<Img> for ProbeAware {
        type State = ();
        fn recognize(&self, _: LoadInput<'_>) -> FormatMatch {
            FormatMatch::Match
        }
        fn poll_load(&self, _: &mut (), _: &mut LoadContext<'_>) -> Poll<Result<Img, LoadError>> {
            panic!("metadata must not decode pixels");
        }
    }
    impl ProbeLoader<Img> for ProbeAware {
        fn poll_probe(
            &self,
            _: &mut (),
            _: &mut LoadContext<'_>,
        ) -> Poll<Result<ImgMeta, LoadError>> {
            Poll::Ready(Ok(ImgMeta { w: 64, h: 32 }))
        }
    }
    let manager = super::super::ResourceManager::new(
        crate::core::cache::MaxSize::Count(4),
        Img {
            data: String::new(),
            w: 1,
            h: 1,
        },
    );
    manager.add_probed_loader(ProbeAware);
    assert_eq!(manager.probe("hero"), Some(ImgMeta { w: 64, h: 32 }));
}
