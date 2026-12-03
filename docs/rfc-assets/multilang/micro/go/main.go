package main

import (
	"errors"
	"os"
)

var sink int

//go:noinline
func cleanup() { sink++ }

//go:noinline
func mayPanic(a int) {
	if a == 7 {
		panic("seven")
	}
}

//go:noinline
func worker(a int) { sink += a }

//go:noinline
func plain(a int) int {
	if a > 0 {
		return 1
	}
	return 0
}

//go:noinline
func withDefer(a int) int {
	defer cleanup()
	if a > 0 {
		return 1
	}
	return 0
}

//go:noinline
func withPanic(a int) int {
	if a < 0 {
		panic("neg")
	}
	return a
}

//go:noinline
func withRecover(a int) (r int) {
	defer func() {
		if x := recover(); x != nil {
			r = -1
		}
	}()
	mayPanic(a)
	return 0
}

//go:noinline
func withGo(a int) {
	go worker(a)
}

//go:noinline
func withSelect(c, d chan int) int {
	select {
	case x := <-c:
		return x
	case y := <-d:
		return y
	}
}

//go:noinline
func withIndex(s []int, i int) int { return s[i] }

//go:noinline
func multiRet(a int) (int, error) {
	if a < 0 {
		return 0, errors.New("neg")
	}
	return a, nil
}

//go:noinline
func withString(s string) int {
	n := 0
	for _, c := range s {
		if c == 'a' {
			n++
		}
	}
	return n
}

//go:noinline
func withIface(e error) string {
	if e == nil {
		return ""
	}
	return e.Error()
}

func main() {
	a := len(os.Args)
	c, d := make(chan int, 1), make(chan int, 1)
	c <- 1
	_, err := multiRet(a)
	println(plain(a), withDefer(a), withPanic(a), withRecover(a), withIndex([]int{1, 2, 3}, a%3), withSelect(c, d), withString("banana"), withIface(err))
	withGo(a)
}
