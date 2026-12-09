#[inline(never)]
fn choose(x: u32) -> u32 {
    if x > 5 { x + 1 } else { x - 1 }
}
#[inline(never)]
fn generic<T: Copy>(x: T) -> T {
    x
}
struct A(u32);
impl A {
    #[inline(never)]
    fn read(&self) -> u32 { self.0 }
}
struct B(u32);
impl B {
    #[inline(never)]
    fn read(&self) -> u32 { self.0 + 1 }
}
macro_rules! generated {
    () => {
        #[inline(never)]
        fn generated_fn(x: u32) -> u32 { x + 8 }
    }
}
generated!();
#[inline(never)]
fn outer(x: u32) -> u32 {
    let f = |v| v + 3;
    f(x)
}
#[cfg(feature = "selected")]
fn main() {
    let v = std::hint::black_box(7_u32);
    std::hint::black_box(choose(v));
    std::hint::black_box(generic(v));
    std::hint::black_box(generic(v as u64));
    std::hint::black_box(A(v).read());
    std::hint::black_box(B(v).read());
    std::hint::black_box(generated_fn(v));
    std::hint::black_box(outer(v));
}
