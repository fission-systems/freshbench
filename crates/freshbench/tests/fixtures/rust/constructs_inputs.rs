// Constructs that made `rust_mir::parse` reject a whole crate. `constructs_inputs.mir`
// is the pinned rustc's output for this file on x86-64 (`asm!`):
//   rustc --edition 2021 --crate-type lib --crate-name constructs_inputs -C opt-level=0
//     -C overflow-checks=no -C debug-assertions=no --emit=mir=constructs_inputs.mir
//     constructs_inputs.rs
#![allow(dead_code)]
pub struct P;
impl P {
    pub const A: u32 = 1;
    pub const B: u32 = 2;
    pub fn first() -> &'static u32 { &1 }
    pub fn second() -> &'static u32 { &2 }
}
macro_rules! unit {
    ($t:ident) => { pub struct $t; impl $t { pub fn v(x: u32) -> u32 { x } } };
}
unit!(M1);
unit!(M2);
pub fn same_path(x: bool) -> u32 {
    if x { static V: u32 = 1; V } else { static V: u32 = 2; V }
}
pub fn id(x: u32) -> u32 { x }
pub fn arr() -> [u8; 4] { [0; 4] }
pub fn reify() -> fn(u32) -> u32 { id }
pub fn reify_array() -> fn() -> [u8; 4] { arr }
pub fn boxed(y: u32) -> Box<dyn FnMut(u32) -> u32> { Box::new(move |z| z + y) }
pub static TABLE: [fn(u32) -> u32; 1] = [id];
pub fn through_table(i: usize) -> u32 { TABLE[i](1) }
pub static EMPTY: &[u32] = &[];
pub fn empty_len() -> usize { EMPTY.len() }
pub trait Value: Sync { fn value(&self) -> u32; }
pub struct Q;
impl Value for Q { fn value(&self) -> u32 { 1 } }
pub static DYNAMIC: &dyn Value = &Q;
pub fn through_vtable() -> u32 { DYNAMIC.value() }
extern "C" { pub static OUTSIDE: u32; }
pub static BORROWED: &u32 = unsafe { &OUTSIDE };
pub fn outside() -> u32 { *BORROWED }
pub const DELAY: std::time::Duration = std::time::Duration::from_secs(3);
pub fn delay() -> u64 { DELAY.as_secs() }
pub fn inline_const() -> u32 { const { 3 + 4 } }
pub fn quote(out: &mut String) { out.push('"'); out.push('\''); out.push_str("a -> b"); }
pub fn one() -> u32 { 1 }
pub static POINTER: fn() -> u32 = one;
pub fn through_pointer() -> u32 { POINTER() }
pub fn has_asm(x: u64) -> u64 {
    let y: u64;
    unsafe { std::arch::asm!("mov {0}, {1} /* -> */", out(reg) y, in(reg) x) }
    y
}
pub fn asm_lines() { unsafe { std::arch::asm!("nop", "nop /* \" */") } }
pub fn asm_noreturn() -> ! { unsafe { std::arch::asm!("ud2", options(noreturn)) } }
pub static SOURCE: u32 = 5;
pub const ALIAS: &u32 = &SOURCE;
pub fn through_alias() -> u32 { *ALIAS }
pub fn read_source() -> u32 { SOURCE }
pub fn asm_goto() -> u32 {
    let mut r = 0;
    unsafe { std::arch::asm!("jmp {}", label { r = 1; }) }
    r
}
pub fn asm_goto_two(r: &mut u32) {
    unsafe {
        std::arch::asm!("jmp {}", "jmp {}", label { *r = 1 }, label { *r = 2 }, options(noreturn))
    }
}
pub static ID: std::any::TypeId = std::any::TypeId::of::<u32>();
pub fn read_id() -> std::any::TypeId { ID }
pub fn control(x: u32) -> u32 { if x > 1 { x - 1 } else { x + 1 } }
