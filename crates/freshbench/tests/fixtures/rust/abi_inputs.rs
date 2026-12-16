#![no_std]
#[repr(C)]
pub struct CRecord {
    pub tag: u8,
    pub value: u64,
    pub tail: u16,
}
pub struct RustRecord {
    pub tag: u8,
    pub value: u64,
    pub tail: u16,
}
pub enum Choice {
    A(u8),
    B(u32),
    C,
}
pub trait Value {
    fn value(&self) -> u32;
}
#[unsafe(no_mangle)]
pub fn scalar(a: u32, b: f64, c: bool, p: &u32) -> u32 {
    let _ = (b, c, p);
    a
}
#[unsafe(no_mangle)]
pub fn thin(p: &CRecord) -> u8 {
    p.tag
}
#[unsafe(no_mangle)]
pub fn rust_record(p: &RustRecord) -> u8 {
    p.tag
}
#[unsafe(no_mangle)]
pub fn by_value(p: CRecord) -> u8 {
    p.tag
}
#[unsafe(no_mangle)]
pub fn text(a: &str) -> usize {
    a.len()
}
#[unsafe(no_mangle)]
pub fn slice(a: &[u16]) -> usize {
    a.len()
}
#[unsafe(no_mangle)]
pub fn object(a: &dyn Value) -> &dyn Value {
    a
}
#[unsafe(no_mangle)]
pub fn tagged(a: Choice) -> Choice {
    a
}
#[unsafe(no_mangle)]
pub fn niche(a: Option<&u32>) -> Option<&u32> {
    a
}
#[unsafe(no_mangle)]
pub fn result(a: Result<u16, u8>) -> Result<u16, u8> {
    a
}
#[unsafe(no_mangle)]
pub fn aggregate_return(a: u64) -> CRecord {
    CRecord {
        tag: 0,
        value: a,
        tail: 0,
    }
}
#[unsafe(no_mangle)]
pub fn unit(a: u8) {
    let _ = a;
}
#[unsafe(no_mangle)]
pub fn wide(a: u128) -> u128 {
    a
}
#[unsafe(no_mangle)]
pub fn zst(a: ()) {
    let _ = a;
}
