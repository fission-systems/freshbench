// Compile-only fixture for tests/go_dwarf.rs: built for linux/amd64 and
// linux/arm64 in both corpus configurations (gc-Nl and gc-default) and read
// as data, never executed.
package main

import "unsafe"

type T struct{ a, b int }

//go:noinline
func widths(a bool, b byte, c int16, d int32, e int64, f uint, g uintptr, h float32, i float64) float64 {
	if a {
		return float64(b) + float64(c) + float64(d) + float64(e) + float64(f) + float64(g) + float64(h) + i
	}
	return 0
}

//go:noinline
func pointerShaped(p *T, u unsafe.Pointer, m map[string]int, c chan int) int {
	return p.a + len(m) + cap(c) + int(uintptr(u))
}

//go:noinline
func funcArg(f func(int) int) int { return f(1) }

//go:noinline
func namedResults(a int) (x, y int) { x, y = a, a+1; return }

//go:noinline
func unnamedResults(a int) (int, bool) { return a, a > 0 }

//go:noinline
func (t T) valueMethod(k int) int { return t.a + k }

//go:noinline
func (t *T) pointerMethod(k int) int { return t.b + k }

// The body never needs the dictionary.
//
//go:noinline
func unusedDict[V int | int64](v V) V { return v + 1 }

var sinkAny any

// Boxing v needs its type descriptor, which comes from the dictionary.
//
//go:noinline
func usedDict[V any](v V) bool { sinkAny = v; return sinkAny != nil }

// Inlined at its direct call and also kept out of line for the function value.
func inlinedToo(a int, b int32) int64 { return int64(a) * int64(b) }

var sinkFn func(int, int32) int64

func main() {
	t := T{1, 2}
	sinkFn = inlinedToo
	println(widths(true, 1, 2, 3, 4, 5, 6, 7, 8), pointerShaped(&t, nil, map[string]int{"a": 1}, make(chan int, 1)),
		funcArg(func(x int) int { return x }), t.valueMethod(1), t.pointerMethod(2),
		unusedDict(7), unusedDict(int64(8)), usedDict(9), inlinedToo(3, 4), sinkFn(5, 6))
	x, y := namedResults(1)
	z, ok := unnamedResults(2)
	println(x, y, z, ok)
}
