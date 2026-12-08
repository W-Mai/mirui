//! Binary form of an [`ApiDescription`] for `mircc --extension <file>`.
//!
//! [`encode`] and [`decode`] are lossless: `decode(&encode(d))` compares
//! equal to `d`, including the fingerprint. Decoding leaks the owned data to
//! obtain the same `'static` types the annotation produces; a compiler loads
//! a handful of descriptions once per process.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use super::{
    AliasDesc, ApiDescription, Caps, ChildRule, ComponentDesc, ComponentKind, ComposeDesc,
    ConstDesc, Derives, EventDesc, EventSourceDesc, FieldDesc, FnDesc, ImplDesc, ModelDesc,
    ModuleDesc, ParamDesc, ParamKind, PropDesc, Receiver, ResourceDesc, RouteKind, Shape,
    TraitDesc, TyRef, TypeAliasDesc, TypeDesc, TypeKind, TypeParamDesc, TypePath, VariantDesc,
    WidgetDesc,
};
use crate::widget::DefaultDirection;

const MAGIC: &[u8; 8] = b"MIRUIAPI";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    BadMagic,
    UnsupportedVersion(u16),
    Truncated,
    BadTag {
        what: &'static str,
        tag: u8,
    },
    BadUtf8,
    /// The stored fingerprint does not match the decoded contents.
    Fingerprint,
    TrailingBytes,
}

// ---------------------------------------------------------------------------
// encoding
// ---------------------------------------------------------------------------

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }
    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
    }
    fn opt_str(&mut self, s: Option<&str>) {
        match s {
            Some(s) => {
                self.u8(1);
                self.str(s);
            }
            None => self.u8(0),
        }
    }
    fn list<T>(&mut self, items: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.u32(items.len() as u32);
        for item in items {
            f(self, item);
        }
    }

    fn ty(&mut self, t: &TyRef) {
        match t {
            TyRef::Unit => self.u8(0),
            TyRef::Bool => self.u8(1),
            TyRef::Char => self.u8(2),
            TyRef::I8 => self.u8(3),
            TyRef::I16 => self.u8(4),
            TyRef::I32 => self.u8(5),
            TyRef::I64 => self.u8(6),
            TyRef::Isize => self.u8(7),
            TyRef::U8 => self.u8(8),
            TyRef::U16 => self.u8(9),
            TyRef::U32 => self.u8(10),
            TyRef::U64 => self.u8(11),
            TyRef::Usize => self.u8(12),
            TyRef::F32 => self.u8(13),
            TyRef::F64 => self.u8(14),
            TyRef::Str => self.u8(15),
            TyRef::String => self.u8(16),
            TyRef::Named(p) => {
                self.u8(17);
                self.str(p.namespace);
                self.str(p.name);
                self.list(p.args, |w, t| w.ty(t));
            }
            TyRef::Option(t) => {
                self.u8(18);
                self.ty(t);
            }
            TyRef::Result(a, b) => {
                self.u8(19);
                self.ty(a);
                self.ty(b);
            }
            TyRef::Tuple(list) => {
                self.u8(20);
                self.list(list, |w, t| w.ty(t));
            }
            TyRef::Array(t, n) => {
                self.u8(21);
                self.ty(t);
                self.u32(*n);
            }
            TyRef::Slice(t) => {
                self.u8(22);
                self.ty(t);
            }
            TyRef::Ref(t) => {
                self.u8(23);
                self.ty(t);
            }
            TyRef::RefMut(t) => {
                self.u8(24);
                self.ty(t);
            }
            TyRef::Vec(t) => {
                self.u8(25);
                self.ty(t);
            }
            TyRef::BoundedVec(t, n) => {
                self.u8(26);
                self.ty(t);
                self.u32(*n);
            }
            TyRef::FnPtr(args, ret) => {
                self.u8(27);
                self.list(args, |w, t| w.ty(t));
                self.ty(ret);
            }
            TyRef::Closure(args, ret) => {
                self.u8(28);
                self.list(args, |w, t| w.ty(t));
                self.ty(ret);
            }
            TyRef::Generic(n) => {
                self.u8(29);
                self.u8(*n);
            }
            TyRef::Into(t) => {
                self.u8(30);
                self.ty(t);
            }
            TyRef::Param(n) => {
                self.u8(31);
                self.u8(*n);
            }
            TyRef::IntoIter(t) => {
                self.u8(32);
                self.ty(t);
            }
            TyRef::Cow(t) => {
                self.u8(33);
                self.ty(t);
            }
        }
    }

    fn fields(&mut self, list: &[FieldDesc]) {
        self.list(list, |w, f| {
            w.str(f.name);
            w.ty(&f.ty);
        });
    }

    fn params(&mut self, list: &[ParamDesc]) {
        self.list(list, |w, p| {
            w.str(p.name);
            w.ty(&p.ty);
        });
    }

    fn props(&mut self, list: &[PropDesc]) {
        self.list(list, |w, p| {
            w.str(p.name);
            w.ty(&p.ty);
            w.bool(p.reactive);
            w.bool(p.responsive);
            w.bool(p.apply_first);
            w.u8(p.effect_role as u8);
        });
    }

    fn fn_desc(&mut self, f: &FnDesc) {
        self.str(f.name);
        self.u8(f.receiver as u8);
        self.params(f.params);
        self.ty(&f.ret);
        self.u8(f.caps.0);
        self.bool(f.is_const);
        self.type_params(f.erased);
    }

    fn fns(&mut self, list: &[FnDesc]) {
        self.list(list, |w, f| w.fn_desc(f));
    }

    fn type_params(&mut self, list: &[TypeParamDesc]) {
        self.list(list, |w, g| {
            w.str(g.name);
            match g.kind {
                ParamKind::Value { eq, ord } => {
                    w.u8(0);
                    w.bool(eq);
                    w.bool(ord);
                }
                ParamKind::Model => w.u8(1),
            }
        });
    }

    fn consts(&mut self, list: &[ConstDesc]) {
        self.list(list, |w, c| {
            w.str(c.name);
            w.ty(&c.ty);
            w.bool(c.is_static);
        });
    }

    fn type_desc(&mut self, t: &TypeDesc) {
        self.str(t.name);
        self.type_params(t.generics);
        self.u16(t.derives.0);
        match t.kind {
            TypeKind::Struct { shape, fields } => {
                self.u8(0);
                self.u8(shape as u8);
                self.fields(fields);
            }
            TypeKind::Enum { variants } => {
                self.u8(1);
                self.list(variants, |w, v| {
                    w.str(v.name);
                    w.u64(v.discriminant as u64);
                    w.u8(v.shape as u8);
                    w.fields(v.fields);
                });
            }
            TypeKind::Opaque { slots } => {
                self.u8(2);
                self.u16(slots);
            }
            TypeKind::Packed { slots, fields } => {
                self.u8(3);
                self.u16(slots);
                self.fields(fields);
            }
        }
    }
}

/// Serialize a description.
pub fn encode(d: &ApiDescription) -> Vec<u8> {
    let mut w = W(Vec::new());
    w.0.extend_from_slice(MAGIC);
    w.u16(super::API_FORMAT_VERSION);
    w.str(d.namespace);
    w.str(d.mount);
    w.u32(d.version);
    w.u64(d.fingerprint);
    w.list(d.types, |w, t| w.type_desc(t));
    w.list(d.impls, |w, i| {
        w.ty(&i.self_ty);
        w.opt_str(i.trait_name);
        w.consts(i.consts);
        w.fns(i.fns);
    });
    w.list(d.modules, |w, m| {
        w.str(m.path);
        w.consts(m.consts);
        w.fns(m.fns);
    });
    w.list(d.aliases, |w, a| {
        w.str(a.path);
        w.opt_str(a.namespace);
        w.str(a.target);
    });
    w.list(d.type_aliases, |w, a| {
        w.str(a.module);
        w.str(a.name);
        w.list(a.params, |w, p| w.str(p));
        w.ty(&a.target);
    });
    w.list(d.resources, |w, r| {
        w.ty(&r.ty);
        w.bool(r.writable);
        w.bool(r.notify);
    });
    w.fns(d.commands);
    w.list(d.events, |w, e| {
        w.str(e.name);
        w.ty(&e.payload);
        w.u8(e.route as u8);
        w.ty(&e.result);
        w.params(e.options);
        w.bool(e.emittable);
        w.u8(e.source.tag());
        if let EventSourceDesc::Widget(name) = e.source {
            w.str(name);
        }
        w.bool(e.gesture);
    });
    w.list(d.widgets, |w, x| {
        w.str(x.name);
        w.opt_str(x.primary_prop);
        w.u8(x.default_direction as u8);
        w.bool(x.greedy_viewport);
        w.u8(x.children as u8);
        w.props(x.props);
        w.list(x.events, |w, e| w.str(e));
    });
    w.props(d.common_props);
    w.list(d.components, |w, c| {
        w.str(c.name);
        w.u8(c.kind as u8);
        w.params(c.params);
        w.fns(c.builders);
        w.bool(c.supports_id_ref);
        w.bool(c.run_before_props);
        w.fields(c.fields);
    });
    w.list(d.models, |w, m| {
        w.str(m.name);
        w.type_params(m.generics);
        w.fields(m.fields);
        w.fns(m.methods);
        w.fns(m.constructors);
        w.fns(m.prepared);
    });
    w.list(d.composes, |w, c| {
        w.str(c.name);
        w.params(c.params);
    });
    if !d.traits.is_empty() {
        w.list(d.traits, |w, t| {
            w.str(t.name);
            w.list(t.assoc_types, |w, a| w.str(a));
            w.fns(t.methods);
        });
    }
    w.0
}

// ---------------------------------------------------------------------------
// decoding
// ---------------------------------------------------------------------------

struct R<'a> {
    bytes: &'a [u8],
    at: usize,
}

type Res<T> = Result<T, WireError>;

fn leak<T>(items: Vec<T>) -> &'static [T] {
    items.leak()
}

fn leak_one<T>(item: T) -> &'static T {
    Box::leak(Box::new(item))
}

impl R<'_> {
    fn take(&mut self, n: usize) -> Res<&[u8]> {
        let end = self.at.checked_add(n).ok_or(WireError::Truncated)?;
        let out = self.bytes.get(self.at..end).ok_or(WireError::Truncated)?;
        self.at = end;
        Ok(out)
    }
    fn u8(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Res<u16> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().expect("2 bytes"),
        ))
    }
    fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }
    fn u64(&mut self) -> Res<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("8 bytes"),
        ))
    }
    fn bool(&mut self) -> Res<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(WireError::BadTag { what: "bool", tag }),
        }
    }
    fn str(&mut self) -> Res<&'static str> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        let s = core::str::from_utf8(bytes).map_err(|_| WireError::BadUtf8)?;
        Ok(String::from(s).leak())
    }
    fn opt_str(&mut self) -> Res<Option<&'static str>> {
        match self.u8()? {
            0 => Ok(None),
            1 => self.str().map(Some),
            tag => Err(WireError::BadTag {
                what: "option",
                tag,
            }),
        }
    }
    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<&'static [T]> {
        let len = self.u32()? as usize;
        // Every entry takes at least one byte; reject absurd lengths early.
        if len > self.bytes.len() - self.at {
            return Err(WireError::Truncated);
        }
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            out.push(f(self)?);
        }
        Ok(leak(out))
    }

    fn ty(&mut self) -> Res<TyRef> {
        Ok(match self.u8()? {
            0 => TyRef::Unit,
            1 => TyRef::Bool,
            2 => TyRef::Char,
            3 => TyRef::I8,
            4 => TyRef::I16,
            5 => TyRef::I32,
            6 => TyRef::I64,
            7 => TyRef::Isize,
            8 => TyRef::U8,
            9 => TyRef::U16,
            10 => TyRef::U32,
            11 => TyRef::U64,
            12 => TyRef::Usize,
            13 => TyRef::F32,
            14 => TyRef::F64,
            15 => TyRef::Str,
            16 => TyRef::String,
            17 => TyRef::Named(TypePath {
                namespace: self.str()?,
                name: self.str()?,
                args: self.list(|r| r.ty())?,
            }),
            18 => TyRef::Option(leak_one(self.ty()?)),
            19 => {
                let a = leak_one(self.ty()?);
                TyRef::Result(a, leak_one(self.ty()?))
            }
            20 => TyRef::Tuple(self.list(|r| r.ty())?),
            21 => {
                let t = leak_one(self.ty()?);
                TyRef::Array(t, self.u32()?)
            }
            22 => TyRef::Slice(leak_one(self.ty()?)),
            23 => TyRef::Ref(leak_one(self.ty()?)),
            24 => TyRef::RefMut(leak_one(self.ty()?)),
            25 => TyRef::Vec(leak_one(self.ty()?)),
            26 => {
                let t = leak_one(self.ty()?);
                TyRef::BoundedVec(t, self.u32()?)
            }
            27 => {
                let args = self.list(|r| r.ty())?;
                TyRef::FnPtr(args, leak_one(self.ty()?))
            }
            28 => {
                let args = self.list(|r| r.ty())?;
                TyRef::Closure(args, leak_one(self.ty()?))
            }
            29 => TyRef::Generic(self.u8()?),
            30 => TyRef::Into(leak_one(self.ty()?)),
            31 => TyRef::Param(self.u8()?),
            32 => TyRef::IntoIter(leak_one(self.ty()?)),
            33 => TyRef::Cow(leak_one(self.ty()?)),
            tag => return Err(WireError::BadTag { what: "type", tag }),
        })
    }

    fn fields(&mut self) -> Res<&'static [FieldDesc]> {
        self.list(|r| {
            Ok(FieldDesc {
                name: r.str()?,
                ty: r.ty()?,
            })
        })
    }

    fn params(&mut self) -> Res<&'static [ParamDesc]> {
        self.list(|r| {
            Ok(ParamDesc {
                name: r.str()?,
                ty: r.ty()?,
            })
        })
    }

    fn props(&mut self) -> Res<&'static [PropDesc]> {
        self.list(|r| {
            Ok(PropDesc {
                name: r.str()?,
                ty: r.ty()?,
                reactive: r.bool()?,
                responsive: r.bool()?,
                apply_first: r.bool()?,
                effect_role: {
                    let tag = r.u8()?;
                    crate::prop::PropertyEffectRole::from_u8(tag).ok_or(WireError::BadTag {
                        what: "effect role",
                        tag,
                    })?
                },
            })
        })
    }

    fn shape(&mut self) -> Res<Shape> {
        match self.u8()? {
            0 => Ok(Shape::Named),
            1 => Ok(Shape::Tuple),
            2 => Ok(Shape::Unit),
            tag => Err(WireError::BadTag { what: "shape", tag }),
        }
    }

    fn fn_desc(&mut self) -> Res<FnDesc> {
        Ok(FnDesc {
            name: self.str()?,
            receiver: match self.u8()? {
                0 => Receiver::None,
                1 => Receiver::Value,
                2 => Receiver::Ref,
                3 => Receiver::RefMut,
                tag => {
                    return Err(WireError::BadTag {
                        what: "receiver",
                        tag,
                    });
                }
            },
            params: self.params()?,
            ret: self.ty()?,
            caps: Caps(self.u8()?),
            is_const: self.bool()?,
            erased: self.type_params()?,
        })
    }

    fn type_params(&mut self) -> Res<&'static [TypeParamDesc]> {
        self.list(|r| {
            let name = r.str()?;
            let kind = match r.u8()? {
                0 => ParamKind::Value {
                    eq: r.bool()?,
                    ord: r.bool()?,
                },
                1 => ParamKind::Model,
                tag => return Err(WireError::BadTag { what: "param", tag }),
            };
            Ok(TypeParamDesc { name, kind })
        })
    }

    fn consts(&mut self) -> Res<&'static [ConstDesc]> {
        self.list(|r| {
            Ok(ConstDesc {
                name: r.str()?,
                ty: r.ty()?,
                is_static: r.bool()?,
            })
        })
    }

    fn fns(&mut self) -> Res<&'static [FnDesc]> {
        self.list(|r| r.fn_desc())
    }

    fn type_desc(&mut self) -> Res<TypeDesc> {
        let name = self.str()?;
        let generics = self.type_params()?;
        let derives = Derives(self.u16()?);
        let kind = match self.u8()? {
            0 => TypeKind::Struct {
                shape: self.shape()?,
                fields: self.fields()?,
            },
            1 => TypeKind::Enum {
                variants: self.list(|r| {
                    Ok(VariantDesc {
                        name: r.str()?,
                        discriminant: r.u64()? as i64,
                        shape: r.shape()?,
                        fields: r.fields()?,
                    })
                })?,
            },
            2 => TypeKind::Opaque { slots: self.u16()? },
            3 => TypeKind::Packed {
                slots: self.u16()?,
                fields: self.fields()?,
            },
            tag => {
                return Err(WireError::BadTag {
                    what: "type kind",
                    tag,
                });
            }
        };
        Ok(TypeDesc {
            name,
            generics,
            kind,
            derives,
        })
    }
}

/// Deserialize a description and check its fingerprint.
pub fn decode(bytes: &[u8]) -> Result<&'static ApiDescription, WireError> {
    let mut r = R { bytes, at: 0 };
    if r.take(MAGIC.len())? != MAGIC {
        return Err(WireError::BadMagic);
    }
    let version = r.u16()?;
    if version != super::API_FORMAT_VERSION {
        return Err(WireError::UnsupportedVersion(version));
    }
    let desc = ApiDescription {
        namespace: r.str()?,
        mount: r.str()?,
        version: r.u32()?,
        fingerprint: r.u64()?,
        types: r.list(|r| r.type_desc())?,
        impls: r.list(|r| {
            Ok(ImplDesc {
                self_ty: r.ty()?,
                trait_name: r.opt_str()?,
                consts: r.consts()?,
                fns: r.fns()?,
            })
        })?,
        modules: r.list(|r| {
            Ok(ModuleDesc {
                path: r.str()?,
                consts: r.consts()?,
                fns: r.fns()?,
            })
        })?,
        aliases: r.list(|r| {
            Ok(AliasDesc {
                path: r.str()?,
                namespace: r.opt_str()?,
                target: r.str()?,
            })
        })?,
        type_aliases: r.list(|r| {
            Ok(TypeAliasDesc {
                module: r.str()?,
                name: r.str()?,
                params: r.list(|r| r.str())?,
                target: r.ty()?,
            })
        })?,
        resources: r.list(|r| {
            Ok(ResourceDesc {
                ty: r.ty()?,
                writable: r.bool()?,
                notify: r.bool()?,
            })
        })?,
        commands: r.fns()?,
        events: r.list(|r| {
            Ok(EventDesc {
                name: r.str()?,
                payload: r.ty()?,
                route: {
                    let tag = r.u8()?;
                    RouteKind::from_u8(tag).ok_or(WireError::BadTag { what: "route", tag })?
                },
                result: r.ty()?,
                options: r.params()?,
                emittable: r.bool()?,
                source: match r.u8()? {
                    0 => EventSourceDesc::Entity,
                    1 => EventSourceDesc::Layout,
                    2 => EventSourceDesc::Scroll,
                    3 => EventSourceDesc::Input,
                    4 => EventSourceDesc::App,
                    5 => EventSourceDesc::Widget(r.str()?),
                    tag => {
                        return Err(WireError::BadTag {
                            what: "event source",
                            tag,
                        });
                    }
                },
                gesture: r.bool()?,
            })
        })?,
        widgets: r.list(|r| {
            Ok(WidgetDesc {
                name: r.str()?,
                primary_prop: r.opt_str()?,
                default_direction: match r.u8()? {
                    0 => DefaultDirection::Row,
                    1 => DefaultDirection::Column,
                    2 => DefaultDirection::Stack,
                    tag => {
                        return Err(WireError::BadTag {
                            what: "direction",
                            tag,
                        });
                    }
                },
                greedy_viewport: r.bool()?,
                children: match r.u8()? {
                    0 => ChildRule::None,
                    1 => ChildRule::Single,
                    2 => ChildRule::Many,
                    tag => {
                        return Err(WireError::BadTag {
                            what: "children",
                            tag,
                        });
                    }
                },
                props: r.props()?,
                events: r.list(|r| r.str())?,
            })
        })?,
        common_props: r.props()?,
        components: r.list(|r| {
            Ok(ComponentDesc {
                name: r.str()?,
                kind: match r.u8()? {
                    0 => ComponentKind::Component,
                    1 => ComponentKind::Enchant,
                    tag => {
                        return Err(WireError::BadTag {
                            what: "component",
                            tag,
                        });
                    }
                },
                params: r.params()?,
                builders: r.fns()?,
                supports_id_ref: r.bool()?,
                run_before_props: r.bool()?,
                fields: r.fields()?,
            })
        })?,
        models: r.list(|r| {
            Ok(ModelDesc {
                name: r.str()?,
                generics: r.type_params()?,
                fields: r.fields()?,
                methods: r.fns()?,
                constructors: r.fns()?,
                prepared: r.fns()?,
            })
        })?,
        composes: r.list(|r| {
            Ok(ComposeDesc {
                name: r.str()?,
                params: r.params()?,
            })
        })?,
        traits: if r.at == bytes.len() {
            &[]
        } else {
            r.list(|r| {
                Ok(TraitDesc {
                    name: r.str()?,
                    assoc_types: r.list(|r| r.str())?,
                    methods: r.fns()?,
                })
            })?
        },
    };
    if r.at != bytes.len() {
        return Err(WireError::TrailingBytes);
    }
    if !desc.is_sealed() {
        return Err(WireError::Fingerprint);
    }
    Ok(leak_one(desc))
}
