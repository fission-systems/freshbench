use std::hint::black_box;

#[inline(never)]
fn plain(a: i32) -> i32 { if a > 0 { 1 } else { 0 } }
#[inline(never)]
fn bounds(s: &[i32], i: usize) -> i32 { s[i] }
#[inline(never)]
fn unwrap_it(o: Option<i32>) -> i32 { o.unwrap() }
#[inline(never)]
fn question(s: &str) -> Result<i32, std::num::ParseIntError> { let v: i32 = s.parse()?; Ok(v + 1) }
#[inline(never)]
fn drop_vec(a: i32) -> i32 { let v = vec![a]; if a > 0 { return v[0]; } 0 }
#[inline(never)]
fn overflow(a: i32, b: i32) -> i32 { a + b }
#[inline(never)]
fn matching(o: Option<u8>) -> u8 { match o { Some(x) => x, None => 0 } }
#[inline(never)]
fn iter_sum(v: &[i32]) -> i32 { v.iter().filter(|x| **x > 0).sum() }
#[inline(never)]
fn generic_max<T: PartialOrd + Copy>(a: T, b: T) -> T { if a > b { a } else { b } }
#[inline(never)]
fn explicit_panic(a: i32) -> i32 { if a < 0 { panic!("neg") } a }
#[inline(never)]
fn string_len(s: &str) -> usize { s.chars().filter(|c| *c == 'a').count() }

fn main() {
    let a = black_box(std::env::args().count() as i32);
    let v = vec![1, 2, 3];
    println!("{} {} {} {:?} {} {} {} {} {} {} {} {}", plain(a), bounds(&v, a as usize % 3), unwrap_it(Some(a)), question("12"),
        drop_vec(a), overflow(a, 2), matching(Some(a as u8)), iter_sum(&v), generic_max(a, 3), generic_max(a as f64, 3.5), explicit_panic(a), string_len("banana"));
}
