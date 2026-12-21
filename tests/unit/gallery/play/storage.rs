use super::*;
use crate::core::storage::MemoryStorage;

fn first_tide_place(model: &TideModel) -> TideCommand {
    for index in 0..36 {
        if model.valid(index) {
            return TideCommand::Place {
                index: index as u8,
                choice: 0,
            };
        }
    }
    panic!("generated island has no valid placement");
}

fn first_echo_step(seed: u32) -> EchoCommand {
    for direction in [
        Direction::Up,
        Direction::Right,
        Direction::Down,
        Direction::Left,
        Direction::Wait,
    ] {
        let mut copy = EchoModel::new(seed);
        if copy.step(direction).contains(ChangeSet::PERSISTENCE) {
            return EchoCommand::Step(direction);
        }
    }
    panic!("generated room has no valid step");
}

#[test]
fn tide_codec_round_trips_and_replays_without_heap_growth() {
    let seed = 73;
    let mut source = TideModel::new(seed);
    let mut log = ReplayLog::<32>::new(ReplayKind::Tidal, seed);
    let place = first_tide_place(&source);
    for command in [place, TideCommand::Undo, place] {
        assert!(
            source
                .apply_command(command)
                .contains(ChangeSet::PERSISTENCE)
        );
        log.record_tide(command).unwrap();
    }
    let mut bytes = [0_u8; 80];
    let len = log.encode_into(&mut bytes).unwrap();
    let decoded = ReplayLog::<32>::decode(&bytes[..len], ReplayKind::Tidal).unwrap();
    let restored = replay_tide(&decoded).unwrap();
    assert_eq!(restored.turn(), source.turn());
    assert_eq!(restored.score(), source.score());
    assert_eq!(restored.history_len(), source.history_len());
    assert_eq!(decoded.len(), 3);
    #[cfg(feature = "persistence")]
    assert_eq!(restored.replay_len(), decoded.len());
}

#[test]
fn echo_codec_round_trips_and_replays() {
    let seed = 91;
    let mut source = EchoModel::new(seed);
    let mut log = ReplayLog::<32>::new(ReplayKind::Echo, seed);
    let step = first_echo_step(seed);
    for command in [step, EchoCommand::Undo, step, EchoCommand::Rewind] {
        assert!(
            source
                .apply_command(command)
                .contains(ChangeSet::PERSISTENCE)
        );
        log.record_echo(command).unwrap();
    }
    let mut bytes = [0_u8; 80];
    let len = log.encode_into(&mut bytes).unwrap();
    let decoded = ReplayLog::<32>::decode(&bytes[..len], ReplayKind::Echo).unwrap();
    let restored = replay_echo(&decoded).unwrap();
    assert_eq!(restored.tick(), source.tick());
    assert_eq!(restored.position(), source.position());
    assert_eq!(restored.ghost_count(), source.ghost_count());
    assert_eq!(restored.route_len(), source.route_len());
    #[cfg(feature = "persistence")]
    assert_eq!(restored.replay_len(), decoded.len());
}

#[test]
fn checksum_kind_capacity_and_semantics_are_validated() {
    let mut log = ReplayLog::<2>::new(ReplayKind::Echo, 5);
    log.record_echo(EchoCommand::Step(Direction::Wait)).unwrap();
    let mut bytes = [0_u8; 32];
    let len = log.encode_into(&mut bytes).unwrap();
    assert!(matches!(
        ReplayLog::<2>::decode(&bytes[..len], ReplayKind::Tidal),
        Err(ReplayError::WrongKind { .. })
    ));
    bytes[HEADER_LEN] ^= 1;
    let Err(error) = ReplayLog::<2>::decode(&bytes[..len], ReplayKind::Echo) else {
        panic!("corrupt checksum was accepted");
    };
    assert_eq!(error, ReplayError::InvalidChecksum);
    let invalid = ReplayLog::<2> {
        events: [
            ReplayEvent {
                opcode: 5,
                argument: 0,
            },
            ReplayEvent::default(),
        ],
        seed: 5,
        len: 1,
        kind: ReplayKind::Echo,
    };
    let Err(error) = replay_echo(&invalid) else {
        panic!("semantically invalid replay was accepted");
    };
    assert_eq!(error, ReplayError::InvalidEvent { index: 0 });
}

#[test]
fn caller_owned_scratch_writes_through_storage_seam() {
    let mut log = ReplayLog::<4>::new(ReplayKind::Tidal, 11);
    let model = TideModel::new(11);
    log.record_tide(first_tide_place(&model)).unwrap();
    let mut scratch = [0_u8; 32];
    let mut storage = MemoryStorage::new();
    let len = log.encode_into(&mut scratch).unwrap();
    storage.write("afterhours", &scratch[..len]).unwrap();
    let stored = storage.read("afterhours").unwrap().unwrap();
    assert_eq!(stored.as_slice(), &scratch[..len]);
    assert!(ReplayLog::<4>::decode(&stored, ReplayKind::Tidal).is_ok());
}

#[test]
fn fixed_log_reports_capacity_and_exact_scratch_requirement() {
    let mut log = ReplayLog::<1>::new(ReplayKind::Echo, 1);
    log.record_echo(EchoCommand::Step(Direction::Wait)).unwrap();
    assert_eq!(
        log.record_echo(EchoCommand::Step(Direction::Wait)),
        Err(ReplayError::Full)
    );
    let mut short = [0_u8; HEADER_LEN + TRAILER_LEN + 1];
    assert_eq!(
        log.encode_into(&mut short),
        Err(ReplayError::BufferTooSmall {
            required: HEADER_LEN + TRAILER_LEN + 2,
            available: HEADER_LEN + TRAILER_LEN + 1,
        })
    );
    assert!(core::mem::size_of::<ReplayLog<64>>() <= 144);
}
