const std = @import("std");

fn fib(n: u32) u64 {
    var a: u64 = 0;
    var b: u64 = 1;
    var i: u32 = 0;
    while (i < n) : (i += 1) {
        const t = a +% b;
        a = b;
        b = t;
    }
    return a;
}

fn classify(x: i64) []const u8 {
    if (x < 0) return "negative";
    return switch (@mod(x, 3)) {
        0 => "three",
        1 => "one",
        else => "two",
    };
}

pub fn main() void {
    var sum: u64 = 0;
    for (0..20) |i| sum +%= fib(@intCast(i));
    std.debug.print("{d} {s}\n", .{ sum, classify(@intCast(sum)) });
}
