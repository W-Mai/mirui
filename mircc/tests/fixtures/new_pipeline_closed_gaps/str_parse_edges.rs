// `parse` range and sign rules per target type, and `split` with `&str`
// and `char` patterns including empty pieces. Native: 1111111.
// expect: 1111111
fn probe() -> i32 {
    let mut r = 0;
    if "300".parse::<u8>().is_err() { r += 1; }
    if "-0".parse::<u8>().is_err() { r += 10; }
    if "-128".parse::<i8>() == Ok(-128) { r += 100; }
    if "+7".parse::<u16>() == Ok(7) { r += 1000; }
    let x: Result<f32, _> = "2.5".parse();
    if x == Ok(2.5) { r += 10000; }
    if "a::b::".split("::").count() == 3 { r += 100000; }
    let mut n = 0;
    for p in ",x,".split(',') { n += p.len() + 1; }
    if n == 4 { r += 1000000; }
    r
}
