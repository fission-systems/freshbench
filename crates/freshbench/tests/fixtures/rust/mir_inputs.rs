pub fn generic<T: Copy>(x: T) -> T { x }
pub fn closure(x: i32) -> i32 { let f = |y: i32| x + y; f(2) }
pub fn choose(x: u8) -> u8 { match x { 0 => 1, 1 => 2, _ => 3 } }
pub fn propagate(x: Result<i32, u8>) -> Result<i32, u8> { Ok(x? + 1) }
pub fn panic_explicit(x: bool) { if x { panic!("explicit"); } }
pub fn checked(a: &[u8], i: usize) -> u8 { a[i] }
pub fn cleanup(s: String, f: fn()) -> usize { f(); s.len() }
pub struct Tuple(pub u8);
pub const VALUE: u8 = 42;
pub fn promoted() -> &'static [u8; 2] { &[1, 2] }
