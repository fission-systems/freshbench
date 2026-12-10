package main

//go:noinline
func scalar(a int32, b uint64, p *int) (r int64) { return int64(a) + int64(b) + int64(*p) }

//go:noinline
func multi(a int) (int, error) { return a, nil }

//go:noinline
func aggregates(s string, sl []int, i any, st struct {
	A int
	B float32
}) int { return len(s) + len(sl) + st.A }

//go:noinline
func noResult(a int) { println(a) }

//go:noinline
func complexArg(a complex64) float32 { return real(a) }
func main() {
	n := 1
	_, _ = multi(n)
	println(scalar(1, 2, &n), aggregates("a", nil, nil, struct {
		A int
		B float32
	}{1, 0}), complexArg(1))
	noResult(n)
}
