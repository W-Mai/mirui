use super::panic_sites;

fn kinds(src: &str) -> Vec<String> {
    let block: syn::Block = syn::parse_str(src).expect("block");
    panic_sites(&block).into_iter().map(|s| s.what).collect()
}

#[test]
fn flags_every_value_dependent_panic() {
    assert_eq!(kinds("{ a[i] }"), ["indexing"]);
    assert_eq!(kinds("{ x.unwrap() }"), ["`.unwrap()`"]);
    assert_eq!(kinds("{ x.expect(\"m\") }"), ["`.expect()`"]);
    assert_eq!(kinds("{ Option::unwrap(x) }"), ["`unwrap`"]);
    assert_eq!(kinds("{ v.remove(i) }"), ["`.remove()`"]);
    assert_eq!(kinds("{ v.insert(i, x) }"), ["`.insert()`"]);
    assert_eq!(kinds("{ v.swap_remove(i) }"), ["`.swap_remove()`"]);
    assert_eq!(kinds("{ a / b }"), ["division by a value"]);
    assert_eq!(kinds("{ a % b }"), ["division by a value"]);
    assert_eq!(kinds("{ a /= b; }"), ["division by a value"]);
    assert_eq!(kinds("{ a / 0 }"), ["division by a value"]);
    assert_eq!(kinds("{ panic!(\"x\") }"), ["`panic!`"]);
    assert_eq!(kinds("{ assert!(i < n); }"), ["`assert!`"]);
    assert_eq!(kinds("{ assert_eq!(a, b); }"), ["`assert_eq!`"]);
    assert_eq!(kinds("{ unreachable!() }"), ["`unreachable!`"]);
    assert_eq!(kinds("{ todo!() }"), ["`todo!`"]);
    assert_eq!(kinds("{ let f = |v: &[u8]| v[0]; f(s) }"), ["indexing"]);
}

#[test]
fn accepts_panic_free_forms() {
    assert!(kinds("{ a.get(i).copied().unwrap_or(0) }").is_empty());
    assert!(kinds("{ a / 2 + b % 16 + c / 2.0 }").is_empty());
    assert!(kinds("{ a.checked_div(b) }").is_empty());
    assert!(kinds("{ debug_assert!(a < b); a }").is_empty());
    assert!(kinds("{ fn inner(a: &[u8]) -> u8 { a[0] } 1 }").is_empty());
}
