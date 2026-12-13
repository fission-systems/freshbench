pub fn unwind_only(s: String, x: bool) -> usize { if x { panic!("boom"); } s.len() }
pub static G: u32 = 7;
pub fn read_static() -> &'static u32 { &G }
pub static mut M: u32 = 1;
pub fn read_static_mut() -> u32 { unsafe { M } }
pub async fn leaf(x: u32) -> u32 { if x > 1 { 2 } else { 3 } }
pub async fn awaits(v: Vec<u32>) -> usize {
    let mut t = 0;
    for x in &v { t += leaf(*x).await as usize; }
    t
}
pub fn async_block(x: u32) -> impl std::future::Future<Output = u32> {
    async move { if x > 1 { 2 } else { 3 } }
}
pub fn async_closure() -> impl std::ops::AsyncFn(u32) -> u32 { async |x| x + 1 }
pub fn ordinary(x: u32) -> u32 { if x > 1 { 2 } else { 3 } }
pub trait Get { fn get(&self) -> &'static u32; }
pub struct Unit;
impl Get for Unit { fn get(&self) -> &'static u32 { static X: u32 = 3; &X } }
impl Unit { pub fn other() -> &'static u32 { static X: u32 = 4; &X } }
