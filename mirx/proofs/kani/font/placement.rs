use super::{ADVANCE_RECORD_LEN, Advances, RASTER_METRICS_RECORD_LEN, RasterMetricsTable};

#[kani::proof]
fn proof_placement_tables_unconstrained_usize_get() {
    let buf: [u8; 16] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= buf.len());
    let ordinal: usize = kani::any();

    if let Ok(adv) = Advances::open(&buf[..len]) {
        assert_eq!(len % ADVANCE_RECORD_LEN, 0);
        let got = adv.get(ordinal);
        assert_eq!(got.is_some(), ordinal < adv.len());
    }

    if let Ok(metrics) = RasterMetricsTable::open(&buf[..len]) {
        assert_eq!(len % RASTER_METRICS_RECORD_LEN, 0);
        let got = metrics.get(ordinal);
        assert_eq!(got.is_some(), ordinal < metrics.len());
    }
}
