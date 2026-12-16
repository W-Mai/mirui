use super::*;
use crate::core::storage::{MemoryStorage, Storage};

#[test]
fn a_mapped_cursor_pins_the_whole_opened_version_after_unlink() {
    use crate::core::resource::{AssetReader, SharedBytes};
    let mut store = MemoryStorage::new();
    store.write("incoming", b"first").unwrap();
    let mut cursor = store.reader("incoming").unwrap().unwrap();
    cursor.read_exact(&mut [0; 2]).unwrap();
    let address = cursor.mapped().unwrap().as_ptr();
    store.remove("incoming").unwrap();
    store.write("incoming", b"second").unwrap();
    let bytes = SharedBytes::from_mapped(cursor).unwrap();
    assert_eq!(&*bytes, b"first");
    assert_eq!(bytes.as_ptr(), address);
}

#[test]
fn opening_memory_snapshots_and_draining_chunks_allocates_nothing() {
    let mut storage = MemoryStorage::new();
    storage.write("value", &[42; 1024]).unwrap();
    let allocations = crate::test_support::tracked_allocations(|| {
        let mut reader = storage.reader("value").unwrap().unwrap();
        let mut chunk = [0; 32];
        for _ in 0..32 {
            reader.read_exact(&mut chunk).unwrap();
            assert_eq!(chunk, [42; 32]);
        }
        assert_eq!(reader.read(&mut chunk), Ok(0));
    });
    assert_eq!(allocations, 0);
}

#[test]
fn snapshots_are_stable_across_replacement_and_removal() {
    let mut storage = MemoryStorage::new();
    assert!(storage.reader("panel").unwrap().is_none());
    storage.writer("panel").unwrap().commit().unwrap();
    let mut empty = storage.reader("panel").unwrap().unwrap();
    let mut buf = [0; 5];
    assert_eq!(empty.read(&mut buf), Ok(0));
    assert_eq!(empty.read_exact(&mut buf), Err(StorageError::UnexpectedEof));

    storage.write("panel", b"first").unwrap();
    let mut left = storage.reader("panel").unwrap().unwrap();
    let mut right = storage.reader("panel").unwrap().unwrap();
    assert_eq!(left.read(&mut []), Ok(0));
    assert_eq!(left.read(&mut buf[..2]), Ok(2));

    let mut replacement = storage.writer("panel").unwrap();
    replacement.write_all(b"sec").unwrap();
    replacement.flush().unwrap();
    assert_eq!(storage.read("panel").unwrap().unwrap(), b"first");
    replacement.write_all(b"ond").unwrap();
    assert_eq!(replacement.commit(), Ok(WriteOutcome::Written));
    assert_eq!(storage.read("panel").unwrap().unwrap(), b"second");

    storage.remove("panel").unwrap();
    assert!(storage.reader("panel").unwrap().is_none());
    left.read_exact(&mut buf[2..]).unwrap();
    assert_eq!(&buf, b"first");
    assert_eq!(left.read(&mut buf), Ok(0));
    right.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"first");
}

#[test]
fn writers_exclude_mutation_of_their_key_only() {
    let mut storage = MemoryStorage::new();
    let mut first = storage.writer("a").unwrap();
    first.write_all(b"abandoned").unwrap();
    assert!(storage.read("a").unwrap().is_none());
    assert!(matches!(
        storage.writer("a"),
        Err(StorageError::Unavailable)
    ));
    assert_eq!(
        storage.write("a", b"locked"),
        Err(StorageError::Unavailable)
    );
    assert_eq!(storage.remove("a"), Err(StorageError::Unavailable));
    storage.write("b", b"other").unwrap();
    drop(first);
    assert!(storage.reader("a").unwrap().is_none());

    storage.write("a", b"abcd").unwrap();
    let mut retry = storage.writer("a").unwrap();
    retry.write_all(b"ab").unwrap();
    retry.write_all(b"cd").unwrap();
    assert_eq!(retry.commit(), Ok(WriteOutcome::Unchanged));
    assert_eq!(storage.read("b").unwrap().unwrap(), b"other");
}

#[derive(Default)]
struct ShortIo {
    published: alloc::rc::Rc<core::cell::Cell<Option<u8>>>,
}

impl StreamingStorage for ShortIo {
    type Snapshot = u8;
    type Pending = (alloc::rc::Rc<core::cell::Cell<Option<u8>>>, u8);

    fn reader(&self, _: &str) -> Result<Option<Reader<Self>>, StorageError> {
        Ok(self.published.get().map(Reader::new))
    }

    fn writer(&mut self, _: &str) -> Result<Writer<Self>, StorageError> {
        Ok(Writer::new((self.published.clone(), 0)))
    }

    fn read_chunk(left: &mut u8, dst: &mut [u8]) -> Result<usize, StorageError> {
        assert!(!dst.is_empty());
        match *left {
            0 => Ok(0),
            240 => Ok(dst.len() + 1),
            241 => Err(StorageError::Io),
            _ => {
                dst[0] = *left;
                *left -= 1;
                Ok(1)
            }
        }
    }

    fn write_chunk((_, sum): &mut Self::Pending, src: &[u8]) -> Result<usize, StorageError> {
        match src[0] {
            255 => Ok(0),
            254 => Ok(src.len() + 1),
            253 => Err(StorageError::Capacity),
            next => {
                *sum += next;
                Ok(1)
            }
        }
    }

    fn flush((_, sum): &mut Self::Pending) -> Result<(), StorageError> {
        if *sum == 252 {
            Err(StorageError::Io)
        } else {
            Ok(())
        }
    }

    fn commit((published, sum): Self::Pending) -> Result<WriteOutcome, StorageError> {
        published.set(Some(sum));
        Ok(WriteOutcome::Written)
    }
}

#[test]
fn short_io_advances_once_and_cannot_commit_a_failed_prefix() {
    let mut storage = ShortIo::default();
    let mut writer = storage.writer("k").unwrap();
    assert_eq!(writer.write(&[]), Ok(0));
    let allocations = crate::test_support::tracked_allocations(|| {
        writer.write_all(&[1, 2, 3]).unwrap();
    });
    assert_eq!(allocations, 0);
    writer.commit().unwrap();
    let mut reader = storage.reader("k").unwrap().unwrap();
    let mut buf = [0; 6];
    assert_eq!(reader.read(&mut []), Ok(0));
    reader.read_exact(&mut buf).unwrap();
    assert_eq!(buf, [6, 5, 4, 3, 2, 1]);
    assert_eq!(
        reader.read_exact(&mut buf),
        Err(StorageError::UnexpectedEof)
    );
    for (value, error) in [
        (255, StorageError::Io),
        (254, StorageError::Io),
        (253, StorageError::Capacity),
        (251, StorageError::Io),
    ] {
        let mut writer = storage.writer("k").unwrap();
        assert_eq!(
            writer.write_all(&[1, value]).and_then(|_| writer.flush()),
            Err(error)
        );
        assert!(writer.write_all(&[]).is_err());
        assert!(writer.commit().is_err());
        assert_eq!(storage.published.get(), Some(6));
    }
    let mut writer = storage.writer("k").unwrap();
    writer.write_all(&[252]).unwrap();
    assert_eq!(writer.commit(), Err(StorageError::Io));
    assert_eq!(storage.published.get(), Some(6));
    for n in [240, 241] {
        assert_eq!(
            Reader::<ShortIo>::new(n).read(&mut buf),
            Err(StorageError::Io)
        );
    }
}
