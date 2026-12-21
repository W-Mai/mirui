use super::Sha256;

#[test]
fn nist_sha256_vectors() {
    let h_empty = Sha256::new().finalize_hex();
    assert_eq!(
        h_empty,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );

    let mut h = Sha256::new();
    h.update(b"abc");
    assert_eq!(
        h.finalize_hex(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
