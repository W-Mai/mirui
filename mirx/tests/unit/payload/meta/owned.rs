use alloc::vec;

use super::*;
use crate::payload::envelope::EnvelopeError;

const EMPTY: [u8; 8] = [0x01, 0x00, 0x00, 0x00, 0x79, 0xb8, 0xf8, 0x99];
const TEXT: [u8; 18] = [
    0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x6b, 0x76, 0x20, 0x0a,
    0xe0, 0xcc,
];
const BYTES: [u8; 19] = [
    0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x62, 0x00, 0xff, 0xe3,
    0x2b, 0x85, 0x94,
];
const EXTENSION: [u8; 21] = [
    0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x80, 0xa5, 0x04, 0x00, 0x00, 0x00, 0x78, 0xde, 0xad, 0xbe,
    0xef, 0xdd, 0x4a, 0x22, 0xdb,
];

fn sample_meta() -> Meta {
    Meta::from_entries(vec![
        MetaEntry::text("a", "12"),
        MetaEntry::bytes("bc", vec![3]),
    ])
}

fn decoded_bytes(meta: &Meta) -> usize {
    meta.entries.len() * size_of::<MetaEntry>()
        + meta
            .entries
            .iter()
            .map(|entry| entry.key.len() + entry.value.wire_parts().2.len())
            .sum::<usize>()
}

fn assert_invalid(meta: &Meta, expected: MetaEncodeError) {
    let mut out = [0xa5; 1];
    assert_eq!(meta.encoded_len(), Err(expected));
    assert_eq!(meta.encode_into(&mut out), Err(expected));
    assert_eq!(meta.encode(), Err(expected));
    assert_eq!(out, [0xa5]);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReserveRequest {
    Entries(usize),
    String(usize),
    Bytes(usize),
}

#[derive(Default)]
struct TrackingAllocator {
    fail_at: Option<usize>,
    requests: Vec<ReserveRequest>,
}

impl TrackingAllocator {
    fn failing(fail_at: usize) -> Self {
        Self {
            fail_at: Some(fail_at),
            requests: Vec::new(),
        }
    }

    fn record(&mut self, request: ReserveRequest) -> Result<(), MetaDecodeError> {
        let call = self.requests.len();
        self.requests.push(request);
        if self.fail_at == Some(call) {
            return Err(MetaDecodeError::AllocationFailed);
        }
        Ok(())
    }
}

impl DecodeAllocator for TrackingAllocator {
    fn reserve_entries(
        &mut self,
        entries: &mut Vec<MetaEntry>,
        count: usize,
    ) -> Result<(), MetaDecodeError> {
        self.record(ReserveRequest::Entries(count))?;
        CheckedDecodeAllocator.reserve_entries(entries, count)
    }

    fn copy_string(&mut self, value: &str) -> Result<String, MetaDecodeError> {
        self.record(ReserveRequest::String(value.len()))?;
        CheckedDecodeAllocator.copy_string(value)
    }

    fn copy_bytes(&mut self, value: &[u8]) -> Result<Vec<u8>, MetaDecodeError> {
        self.record(ReserveRequest::Bytes(value.len()))?;
        CheckedDecodeAllocator.copy_bytes(value)
    }
}

#[test]
fn owned_values_decode_and_encode_the_independent_literals() {
    let cases = [
        (Meta::new(), EMPTY.as_slice()),
        (
            Meta::from_entries(vec![MetaEntry::text("k", "v")]),
            TEXT.as_slice(),
        ),
        (
            Meta::from_entries(vec![MetaEntry::bytes("b", vec![0x00, 0xff])]),
            BYTES.as_slice(),
        ),
        (
            Meta::from_entries(vec![MetaEntry::extension(
                "x",
                0x80,
                0xa5,
                vec![0xde, 0xad, 0xbe, 0xef],
            )]),
            EXTENSION.as_slice(),
        ),
    ];

    for (expected, literal) in cases {
        let decoded = Meta::decode_with_limits(literal, &PayloadLimits::HOST).unwrap();
        assert_eq!(decoded, expected);
        assert_eq!(expected.encoded_len(), Ok(literal.len()));
        assert_eq!(expected.encode().unwrap(), literal);
    }
}

#[test]
fn every_noncanonical_kind_flags_pair_round_trips_as_an_extension() {
    let meta = Meta::from_entries(vec![
        MetaEntry::extension("text-flags", 0, 1, vec![0xff]),
        MetaEntry::extension("bytes-flags", 1, 0x80, vec![0xfe]),
        MetaEntry::extension("reserved", 2, 0, vec![0xfd]),
        MetaEntry::extension("application", 0xff, 0xa5, vec![0xfc]),
    ]);
    let payload = meta.encode().unwrap();
    let decoded = Meta::decode_with_limits(&payload, &PayloadLimits::HOST).unwrap();
    assert_eq!(decoded, meta);
    assert_eq!(decoded.encode().unwrap(), payload);
}

#[test]
fn decoded_budget_precedes_crc_and_every_owned_reserve() {
    let meta = sample_meta();
    let payload = meta.encode().unwrap();
    let needed = decoded_bytes(&meta);
    let exact = PayloadLimits::HOST
        .with_max_meta_entries(2)
        .with_max_meta_bytes(6)
        .with_max_decoded_bytes(needed);

    let mut corrupt = payload.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0x80;

    let mut limited_allocator = TrackingAllocator::default();
    assert_eq!(
        decode_payload_with_allocator(
            &corrupt,
            &exact.with_max_decoded_bytes(needed - 1),
            &mut limited_allocator,
        ),
        Err(MetaDecodeError::DecodedBytesLimitExceeded {
            needed,
            limit: needed - 1,
        })
    );
    assert!(limited_allocator.requests.is_empty());

    let mut crc_allocator = TrackingAllocator::default();
    assert!(matches!(
        decode_payload_with_allocator(&corrupt, &exact, &mut crc_allocator),
        Err(MetaDecodeError::CrcMismatch { .. })
    ));
    assert!(crc_allocator.requests.is_empty());

    let mut allocator = TrackingAllocator::default();
    assert_eq!(
        decode_payload_with_allocator(&payload, &exact, &mut allocator),
        Ok(meta)
    );
    assert_eq!(
        allocator.requests,
        [
            ReserveRequest::Entries(2),
            ReserveRequest::String(1),
            ReserveRequest::String(2),
            ReserveRequest::String(2),
            ReserveRequest::Bytes(1),
        ]
    );
}

#[test]
fn owned_decode_reports_every_component_reserve_failure() {
    let meta = sample_meta();
    let payload = meta.encode().unwrap();
    let limits = PayloadLimits::HOST.with_max_decoded_bytes(decoded_bytes(&meta));
    let request_count = 5;

    for fail_at in 0..request_count {
        let mut allocator = TrackingAllocator::failing(fail_at);
        assert_eq!(
            decode_payload_with_allocator(&payload, &limits, &mut allocator),
            Err(MetaDecodeError::AllocationFailed)
        );
        assert_eq!(allocator.requests.len(), fail_at + 1);
    }
}

#[test]
fn positional_crud_preserves_order_and_is_failure_atomic() {
    let mut meta = Meta::from_entries(vec![MetaEntry::text("a", "0"), MetaEntry::text("a", "2")]);
    meta.insert(1, MetaEntry::text("a", "1")).unwrap();
    meta.push(MetaEntry::new("A", MetaValue::Text(String::from("3"))))
        .unwrap();
    assert_eq!(
        meta.entries
            .iter()
            .map(|entry| entry.value.wire_parts().2)
            .collect::<Vec<_>>(),
        [
            b"0".as_slice(),
            b"1".as_slice(),
            b"2".as_slice(),
            b"3".as_slice()
        ]
    );

    let snapshot = meta.clone();
    let pointer = meta.entries.as_ptr();
    assert_eq!(
        meta.insert_with(1, MetaEntry::text("x", "x"), |_| {
            Err(MetaMutationError::AllocationFailed)
        }),
        Err(MetaMutationError::AllocationFailed)
    );
    assert_eq!(meta, snapshot);
    assert_eq!(meta.entries.as_ptr(), pointer);
    assert_eq!(
        meta.insert_with(99, MetaEntry::text("x", "x"), |_| unreachable!()),
        Err(MetaMutationError::IndexOutOfBounds { index: 99, len: 4 })
    );

    let replaced = meta.replace(1, MetaEntry::bytes("b", vec![9])).unwrap();
    assert_eq!(replaced, MetaEntry::text("a", "1"));
    assert_eq!(meta.remove(1).unwrap(), MetaEntry::bytes("b", vec![9]));
    assert_eq!(meta.remove_all("a"), 2);
    assert_eq!(meta.remove_all("a"), 0);
    assert_eq!(meta.entries, [MetaEntry::text("A", "3")]);
    assert_eq!(
        meta.replace(1, MetaEntry::text("x", "x")),
        Err(MetaMutationError::IndexOutOfBounds { index: 1, len: 1 })
    );
    assert_eq!(
        meta.remove(1),
        Err(MetaMutationError::IndexOutOfBounds { index: 1, len: 1 })
    );
}

#[test]
fn checked_encoder_rejects_invalid_keys_and_ambiguous_extensions_first() {
    let empty = Meta::from_entries(vec![MetaEntry::text("", "value")]);
    assert_invalid(
        &empty,
        invalid_payload(MetaDecodeError::EmptyKey { index: 0 }),
    );

    let nul = Meta::from_entries(vec![MetaEntry::text("bad\0key", "value")]);
    assert_invalid(
        &nul,
        invalid_payload(MetaDecodeError::KeyContainsNul { index: 0 }),
    );

    for (kind, value) in [(0, vec![0xff]), (1, vec![0xfe])] {
        let ambiguous = Meta::from_entries(vec![MetaEntry::extension("key", kind, 0, value)]);
        assert_invalid(
            &ambiguous,
            MetaEncodeError::KnownValueKindAsExtension { index: 0, kind },
        );
    }

    let mut out = [0xa5; 1];
    assert_eq!(
        empty.encode_into(&mut out),
        Err(invalid_payload(MetaDecodeError::EmptyKey { index: 0 }))
    );
    assert_eq!(out, [0xa5]);
    assert_eq!(
        empty.encode_payload_with(|_, _| unreachable!()),
        Err(invalid_payload(MetaDecodeError::EmptyKey { index: 0 }))
    );
}

#[test]
fn encode_into_is_failure_atomic_suffix_safe_and_reserve_fallible() {
    let meta = sample_meta();
    let expected = meta.encode().unwrap();
    let needed = expected.len();

    let mut short = vec![0xa5; needed - 1];
    let before = short.clone();
    assert_eq!(
        meta.encode_into(&mut short),
        Err(MetaEncodeError::BufferTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert_eq!(short, before);

    let mut out = vec![0xa5; needed + 3];
    assert_eq!(meta.encode_into(&mut out), Ok(needed));
    assert_eq!(&out[..needed], expected);
    assert_eq!(&out[needed..], &[0xa5; 3]);

    assert_eq!(
        meta.encode_payload_with(|_, requested| {
            assert_eq!(requested, needed);
            Err(MetaEncodeError::AllocationFailed)
        }),
        Err(MetaEncodeError::AllocationFailed)
    );
    let mut requested = 0;
    let encoded = meta
        .encode_payload_with(|out, needed| {
            requested = needed;
            out.try_reserve_exact(needed)
                .map_err(|_| MetaEncodeError::AllocationFailed)
        })
        .unwrap();
    assert_eq!(requested, needed);
    assert_eq!(encoded, expected);
}

#[test]
fn payload_plan_matches_only_the_complete_canonical_payload() {
    let meta = sample_meta();
    let plan = meta.payload_plan().unwrap();
    let mut payload = meta.encode().unwrap();
    assert!(plan.equals_payload(&payload));

    for index in 0..payload.len() {
        payload[index] ^= 0x80;
        assert!(!plan.equals_payload(&payload), "changed byte {index}");
        payload[index] ^= 0x80;
    }

    payload[12] ^= 1;
    let covered_len = payload.len() - CRC_TRAILER_LEN;
    let (covered, trailer) = payload.split_at_mut(covered_len);
    let trailer: &mut [u8; CRC_TRAILER_LEN] = trailer.try_into().unwrap();
    write_crc_trailer(covered, trailer);
    assert!(!plan.equals_payload(&payload));

    payload.push(0);
    assert!(!plan.equals_payload(&payload));
    payload.truncate(plan.encoded_len() - 1);
    assert!(!plan.equals_payload(&payload));
}

#[test]
fn plan_limits_use_exact_entry_meta_and_decoded_budgets() {
    let meta = sample_meta();
    let plan = meta.payload_plan().unwrap();
    let decoded = decoded_bytes(&meta);
    let exact = PayloadLimits::HOST
        .with_max_meta_entries(2)
        .with_max_meta_bytes(6)
        .with_max_decoded_bytes(decoded);
    assert_eq!(plan.validate_limits(&exact), Ok(()));
    assert_eq!(
        plan.validate_limits(&exact.with_max_meta_entries(1)),
        Err(MetaDecodeError::TooManyEntries { count: 2, limit: 1 })
    );
    assert_eq!(
        plan.validate_limits(&exact.with_max_meta_bytes(5)),
        Err(MetaDecodeError::MetaBytesLimitExceeded {
            needed: 6,
            limit: 5,
        })
    );
    assert_eq!(
        plan.validate_limits(&exact.with_max_decoded_bytes(decoded - 1)),
        Err(MetaDecodeError::DecodedBytesLimitExceeded {
            needed: decoded,
            limit: decoded - 1,
        })
    );

    let empty = Meta::new();
    assert_eq!(
        empty.payload_plan().unwrap().validate_limits(
            &PayloadLimits::HOST
                .with_max_meta_entries(0)
                .with_max_meta_bytes(0)
                .with_max_decoded_bytes(0),
        ),
        Ok(())
    );
}

#[test]
fn sizing_helpers_cover_every_wire_representation_boundary() {
    assert_eq!(checked_entry_count(u16::MAX as usize), Ok(u16::MAX));
    assert_eq!(
        checked_entry_count(u16::MAX as usize + 1),
        Err(MetaEncodeError::EntryCountOverflow {
            actual: u16::MAX as usize + 1,
        })
    );
    assert!(checked_entry_wire_len(3, u16::MAX as usize, 0).is_ok());
    assert_eq!(
        checked_entry_wire_len(3, u16::MAX as usize + 1, 0),
        Err(MetaEncodeError::KeyLengthOverflow {
            index: 3,
            actual: u16::MAX as usize + 1,
        })
    );

    #[cfg(target_pointer_width = "64")]
    {
        assert!(checked_entry_wire_len(4, 1, u32::MAX as usize).is_ok());
        assert_eq!(
            checked_entry_wire_len(4, 1, u32::MAX as usize + 1),
            Err(MetaEncodeError::ValueLengthOverflow {
                index: 4,
                actual: u32::MAX as usize + 1,
            })
        );

        let largest_value = u32::MAX as usize - 17;
        let largest_entry = checked_entry_wire_len(0, 1, largest_value).unwrap();
        let largest_covered = HEADER_LEN + largest_entry;
        assert_eq!(checked_payload_len(largest_covered), Ok(u32::MAX as usize));
        assert_eq!(
            checked_payload_len(largest_covered + 1),
            Err(EnvelopeError::SizeOverflow)
        );
    }
}
