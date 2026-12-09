pub fn straight(x: u32) -> u32 { x + 1 }
pub fn bounds(a: &[u8], i: usize) -> u8 { a[i] }
pub fn explicit_assert(x: bool) { assert!(x); }
pub fn explicit_assert_eq(x: i32, y: i32) { assert_eq!(x, y); }
pub fn debug_check(x: bool) { debug_assert!(x); }
pub fn counter(mut n: u32) -> u32 {
    let mut total = 0;
    while n > 0 { total += n; n -= 1; }
    total
}
pub fn forever() -> ! { loop {} }
pub fn branching_closure(x: bool) -> i32 {
    let f = |b: bool| if b { 1 } else { 2 };
    f(x)
}
pub fn match_enum(x: Option<i32>) -> i32 { match x { Some(v) => v, None => 0 } }
pub fn match_three(x: u8) -> u8 { match x { 0 => 1, 1 => 2, _ => 3 } }
pub fn fallthrough(x: bool) { if x { panic!("explicit"); } }
pub fn result(x: Result<i32, u8>) -> Result<i32, u8> { Ok(x? + 1) }
pub fn drop_and_call(s: String, f: fn()) -> usize { f(); s.len() }
