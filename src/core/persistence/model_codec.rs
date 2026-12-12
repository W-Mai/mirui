use alloc::rc::Rc;
use alloc::vec::Vec;
use core::marker::PhantomData;

use super::{PersistenceError, archive, value::PersistValue};
use crate::core::model::{Model, PersistModel};

/// Whether encoding produced a complete record or postponed saving.
#[mirui::native(path = "core::persistence")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncodeOutcome {
    /// Submit the complete output buffer to storage, including an empty record.
    Encoded,
    /// Discard this attempt's output and retain the pending save without adding an error.
    Deferred,
}

/// A complete archive format for one Model type.
///
/// Encoding receives the raw Model and a reusable output buffer. Preparation validates all bytes and completes fallible work without modifying the Model. Application consumes that prepared result without allocation, business effects, or additional validation; apply it only to the instance used for preparation, without intervening edits.
pub trait ModelCodec: 'static {
    type Model: Model;
    type Prepared;

    /// Encode the complete storage record. The caller clears `output` before invoking this method. Returning `Deferred` discards any output without releasing its capacity; a subsequent save request can retry. Deferral does not clear previous errors or confirm a save, including during shutdown.
    fn encode(
        &self,
        model: &Self::Model,
        output: &mut Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError>;

    /// Prepare restoration from the complete storage record, with no framework prefix removed.
    fn prepare(
        &self,
        model: &Self::Model,
        bytes: &[u8],
    ) -> Result<Self::Prepared, PersistenceError>;

    /// Commit a successfully prepared restoration to the unchanged source instance.
    fn apply(&self, model: &mut Self::Model, prepared: Self::Prepared);
}

impl<C: ModelCodec + ?Sized> ModelCodec for Rc<C> {
    type Model = C::Model;
    type Prepared = C::Prepared;
    fn encode(
        &self,
        model: &Self::Model,
        output: &mut Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        (**self).encode(model, output)
    }
    fn prepare(
        &self,
        model: &Self::Model,
        bytes: &[u8],
    ) -> Result<Self::Prepared, PersistenceError> {
        (**self).prepare(model, bytes)
    }
    fn apply(&self, model: &mut Self::Model, prepared: Self::Prepared) {
        (**self).apply(model, prepared);
    }
}

/// The generated field archive format for a persistent Model.
#[doc(hidden)]
pub struct FieldCodec<M>(PhantomData<fn() -> M>);

impl<M> Default for FieldCodec<M> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<M: PersistModel + PersistValue> ModelCodec for FieldCodec<M> {
    type Model = M;
    type Prepared = M::Prepared;

    fn encode(&self, model: &M, output: &mut Vec<u8>) -> Result<EncodeOutcome, PersistenceError> {
        archive::encode(&M::SCHEMA, output, |writer| model.encode(writer))?;
        Ok(EncodeOutcome::Encoded)
    }

    fn prepare(&self, model: &M, bytes: &[u8]) -> Result<Self::Prepared, PersistenceError> {
        model.prepare(archive::Archive::parse(bytes)?.root())
    }

    fn apply(&self, model: &mut M, prepared: Self::Prepared) {
        model.apply(prepared);
    }
}

#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_trait_ModelCodec;

impl crate::api::NativeFragment for __native_trait_ModelCodec {
    type Desc = crate::api::TraitDesc;
    const DESC: Self::Desc = {
        use crate::api::{ApiType, Caps, FnDesc, ParamDesc, Receiver, TraitDesc, TyRef};

        const MODEL_TY: TyRef = TyRef::Generic(0);
        const PREPARED_TY: TyRef = TyRef::Generic(1);
        const REF_MODEL: TyRef = TyRef::Ref(&MODEL_TY);
        const REF_MUT_MODEL: TyRef = TyRef::RefMut(&MODEL_TY);
        const VEC_U8: TyRef = TyRef::Vec(&TyRef::U8);
        const REF_MUT_VEC_U8: TyRef = TyRef::RefMut(&VEC_U8);
        const SLICE_U8: TyRef = TyRef::Slice(&TyRef::U8);
        const REF_SLICE_U8: TyRef = TyRef::Ref(&SLICE_U8);
        const OUTCOME_TY: TyRef = <EncodeOutcome as ApiType>::TY;
        const ERR_TY: TyRef = <PersistenceError as ApiType>::TY;
        const ENCODE_RET: TyRef = TyRef::Result(&OUTCOME_TY, &ERR_TY);
        const PREPARE_RET: TyRef = TyRef::Result(&PREPARED_TY, &ERR_TY);

        TraitDesc {
            name: "ModelCodec",
            assoc_types: &["Model", "Prepared"],
            methods: &[
                FnDesc {
                    name: "encode",
                    receiver: Receiver::Ref,
                    params: &[
                        ParamDesc {
                            name: "model",
                            ty: REF_MODEL,
                        },
                        ParamDesc {
                            name: "output",
                            ty: REF_MUT_VEC_U8,
                        },
                    ],
                    ret: ENCODE_RET,
                    caps: Caps::PURE,
                    is_const: false,
                    erased: &[],
                },
                FnDesc {
                    name: "prepare",
                    receiver: Receiver::Ref,
                    params: &[
                        ParamDesc {
                            name: "model",
                            ty: REF_MODEL,
                        },
                        ParamDesc {
                            name: "bytes",
                            ty: REF_SLICE_U8,
                        },
                    ],
                    ret: PREPARE_RET,
                    caps: Caps::PURE,
                    is_const: false,
                    erased: &[],
                },
                FnDesc {
                    name: "apply",
                    receiver: Receiver::Ref,
                    params: &[
                        ParamDesc {
                            name: "model",
                            ty: REF_MUT_MODEL,
                        },
                        ParamDesc {
                            name: "prepared",
                            ty: PREPARED_TY,
                        },
                    ],
                    ret: TyRef::Unit,
                    caps: Caps::PURE,
                    is_const: false,
                    erased: &[],
                },
            ],
        }
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
    for __native_trait_ModelCodec
{
    const THUNKS: &'static [crate::api::Thunk<A>] = &[];
}
