# VECTOR payload

A VECTOR payload stores checked drawing geometry in display order. The payload contains one fixed header followed by a byte-packed operation stream.

```text
VECTOR payload
├─ VectorHeader · 8 B
│  ├─ magic               u8       0x03
│  ├─ version             u8       1
│  ├─ coordinate scale    u8       8 · Q24.8
│  ├─ flags               u8       0
│  └─ body CRC            u32 LE
└─ operation body
   ├─ operation
   ├─ operation
   ├─ ...
   └─ EOF                 u8       0x00
```

All integers are little-endian. Operations are byte-packed and may begin at any address; readers assemble scalar values from bytes instead of performing aligned loads. Container-level chunk alignment controls the physical payload address when a target requires a stronger flash or DMA contract.

Gradient paints carry a nonempty stop list with Q24.8 offsets in `0..=1`. Offsets are nondecreasing; equal offsets define a hard color boundary. VECTOR preflight checks the encoded sequence before allocating decoded scene data, and scene encoders reject invalid lists before returning bytes or modifying caller output.

## Text geometry

Linear and posed text use separate operation tags and fixed record layouts. A run selects one layout for every glyph, so no per-glyph kind byte is stored.

```text
LINEAR_GLYPH_RUN · tag 0x0d
├─ fields                 u8                 bit 0: transform, bit 6: style
├─ font                   ResourceRef
├─ ppem                   u16 LE
├─ run origin             Point<Q24.8>       8 B
├─ color                  RGBA               4 B
├─ opacity                u8
├─ glyph count            varuint
├─ LinearGlyph[count]                        18 B each
│  ├─ glyph ID            u16 LE
│  ├─ origin              Point<Q24.8>       8 B
│  └─ shaping offset      Point<Q24.8>       8 B
├─ affine transform?      6 × Q24.8          24 B   (if fields & 0x01)
└─ glyph style?           2 B or 6 B         (if fields & 0x40)
   ├─ style flags         u8                 bits 0..=3: BOLD|ITALIC|DIM|STRIKETHROUGH
   ├─ underline tag       u8                 bits 0..=6: style (0..=5), bit 7: has_color
   └─ underline color?    RGBA               4 B   (if underline_tag & 0x80)
```

```text
POSED_GLYPH_RUN · tag 0x0e
├─ fields                 u8                 bit 0: transform, bit 6: style
├─ font                   ResourceRef
├─ ppem                   u16 LE
├─ run origin             Point<Q24.8>       8 B
├─ color                  RGBA               4 B
├─ opacity                u8
├─ glyph count            varuint
├─ PosedGlyph[count]                         18 B each
│  ├─ glyph ID            u16 LE
│  ├─ final origin        Point<Q24.8>       8 B
│  └─ unit tangent        Point<Q24.8>       8 B
├─ affine transform?      6 × Q24.8          24 B   (if fields & 0x01)
└─ glyph style?           2 B or 6 B         (if fields & 0x40)
   ├─ style flags         u8                 bits 0..=3: BOLD|ITALIC|DIM|STRIKETHROUGH
   ├─ underline tag       u8                 bits 0..=6: style (0..=5), bit 7: has_color
   └─ underline color?    RGBA               4 B   (if underline_tag & 0x80)
```

The posed record replaces the linear shaping offset with a normalized tangent; it does not add bytes to an individual glyph record. The normal is derived as `(-tangent.y, tangent.x)`. Preflight rejects zero and non-unit tangents before allocating the decoded operation table.

The operation-level affine transform (`FIELD_TRANSFORM = 1 << 0`) is omitted when it is identity. Optional run styling (`FIELD_STYLE = 1 << 6`) is omitted when `GlyphStyle::is_plain()` (`bits == 0` and no underline). When `FIELD_STYLE` is set, the trailing payload encodes:
- `style_flags` (`u8`): bit 0 = `BOLD`, bit 1 = `ITALIC`, bit 2 = `DIM`, bit 3 = `STRIKETHROUGH`; upper bits `4..=7` must be zero (otherwise decoding fails with `CodecError::BadGlyphStyle`).
- `underline_tag` (`u8`): low 7 bits encode `UnderlineStyle` (`0` = none, `1` = `Single`, `2` = `Double`, `3` = `Curly`, `4` = `Dotted`, `5` = `Dashed`); bit 7 (`0x80`) indicates that an explicit `RGBA` underline color (`4 B`) immediately follows (must be `0` when style is `0`).

Posed origins already contain path placement, including shaping offsets mapped onto tangent and normal axes. The source text and semantic path are not duplicated in final render geometry.

## Border overlays

`TAG_BORDER` (`0x05`) packs a 2-bit `OverlayKind` discriminator into bits `3..=4` (`FIELD_OVERLAY_MASK = 0b11 << 3`) of its `fields` byte alongside the standard transform/quad/radius flags:

```text
BORDER · tag 0x05
├─ fields                 u8                 bit 0: transform, bit 1: quad, bit 2: radius,
│                                            bits 3..=4: OverlayKind (0=None, 1=Frame, 2=FocusAccent)
├─ area                   Rect<Q24.8>        16 B
├─ width                  Q24.8              4 B
├─ color                  RGBA               4 B
├─ opacity                u8
├─ affine transform?      6 × Q24.8          24 B   (if fields & 0x01)
├─ quad?                  4 × Point<Q24.8>   32 B   (if fields & 0x02)
└─ radius?                Q24.8              4 B    (if fields & 0x04)
```

Bits `3..=4` value `3` (`0b11`) is reserved and rejected with `CodecError::BadComposite(3)`.

## Shared projective scope

A group holds projective state once for all nested operations.

```text
GROUP_BEGIN · tag 0x01
├─ present slots          varuint
├─ matching GROUP_END     u32 LE
├─ affine transform?      6 × Q24.8          24 B
├─ projective transform?  9 × Q48.16         72 B
├─ opacity?               u8
├─ clip?                  ResourceRef
├─ mask?                  ResourceRef
├─ filter?                ResourceRef
├─ child operation
├─ ...
└─ GROUP_END              u8                  0x02
```

The projective matrix is emitted only when slot bit 6 is present and the matrix is non-identity. Nested scopes compose in scene order. A run keeps its optional local affine transform; the group homography is applied after that local transform.

## Ownership boundary

```text
editable content
└─ text + paragraph style + font + semantic Path
   └─ shaping and path placement
      └─ final VECTOR geometry
         ├─ linear glyph records, or
         └─ posed glyph records
```

Final VECTOR geometry is sufficient for deterministic rendering. Editable content retains the semantic text and `Path` as its authority and regenerates VECTOR geometry when either revision changes. A render-only asset stores only the final run.
