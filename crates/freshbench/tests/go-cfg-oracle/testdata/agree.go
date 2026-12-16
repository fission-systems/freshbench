// Differential input: constructs for which go/cfg and FreshBench's Go source
// CFG (RFC D3, D4) have the same reference policy. Every function and literal
// here must give isomorphic graphs (tests/go_cfg_oracle.rs).
//
// Deliberately absent, because the two policies differ (golden tests in
// src/lang/go_cfg.rs cover them instead):
//   - && || ! in any position: go/cfg keeps a condition as one node,
//     FreshBench lowers short-circuit evaluation to branches;
//   - range loops: FreshBench has a per-iteration advance block on the back
//     edge (as a for clause's post statement), go/cfg has none;
//   - type switches and select: FreshBench dispatches in one multiway node,
//     go/cfg chains two-way tests;
//   - select {}: FreshBench has no successor (it blocks forever), go/cfg ends
//     the path.
package p

func straight(x int) int { x++; return x }

func branch(x bool) int {
	if x {
		return 1
	}
	return 0
}

func ifInit(x int) int {
	if y := x + 1; y > 2 {
		return y
	}
	return x
}

func ifElseChain(x int) int {
	if x < 0 {
		x = -x
	} else if x == 0 {
		x = 1
	} else if x > 100 {
		return 100
	} else {
		x *= 2
	}
	return x
}

func emptyBranches(x bool) int {
	if x {
	} else {
	}
	return 1
}

func deadCode(x int) int {
	return x
	x++
	return 0
}

func forever() {
	for {
	}
}

func foreverWithBreak(x int) int {
	for {
		x--
		if x < 0 {
			break
		}
	}
	return x
}

func whileLoop(x int) int {
	for x > 0 {
		x -= 3
	}
	return x
}

func forClause(n int) int {
	s := 0
	for i := 0; i < n; i++ {
		if i == 3 {
			continue
		}
		if i == 7 {
			break
		}
		s += i
	}
	return s
}

func forPostNoCond(n int) int {
	for i := 0; ; i++ {
		if i > n {
			return i
		}
	}
}

func nestedLabels(n int) int {
	c := 0
outer:
	for i := 0; i < n; i++ {
		for j := 0; j < n; j++ {
			if j == i {
				continue outer
			}
			if j > 10 {
				break outer
			}
			c++
		}
	}
	return c
}

func gotoForward(x int) int {
	if x > 0 {
		goto done
	}
	x = -x
done:
	return x
}

func gotoBackward(x int) int {
again:
	x--
	if x > 0 {
		goto again
	}
	return x
}

func switchTag(x int) int {
	switch x {
	case 1:
		return 10
	case 2, 3:
		x++
	default:
		x = 0
	}
	return x
}

func switchDefaultFirst(x int) int {
	switch x {
	default:
		return 0
	case 4:
		return 4
	case 5:
		return 5
	}
}

func switchTagless(x int) int {
	switch {
	case x < 0:
		return -1
	case x > 0:
		return 1
	}
	return 0
}

func switchInit(x int) int {
	switch y := x * 2; y {
	case 0:
		return 0
	}
	return 1
}

func switchFallthrough(x int) int {
	switch x {
	case 1:
		x += 10
		fallthrough
	case 2:
		x += 20
	case 3:
		return 3
	}
	return x
}

func switchBreakInLoop(n int) int {
	s := 0
	for i := 0; i < n; i++ {
		switch i {
		case 2:
			break
		case 4:
			s--
		}
		s++
	}
	return s
}

func labelledSwitchBreak(n int) int {
	s := 0
loop:
	for i := 0; i < n; i++ {
		switch i {
		case 5:
			break loop
		}
		s += i
	}
	return s
}

func deferAndGo(x int) int {
	defer println(x)
	go println(x + 1)
	if x > 1 {
		return 2
	}
	return 1
}

func closures(x int) func() int {
	f := func() int {
		if x > 0 {
			return 1
		}
		return 2
	}
	defer func() {
		if x > 5 {
			println(x)
		}
	}()
	return f
}

func explicitPanic(x int) int {
	if x < 0 {
		panic("negative")
	}
	return x
}

func parenthesisedPanic(x int) {
	if x == 3 {
		(panic)(x)
	}
	println(x)
}

func panicInLoop(n int) int {
	for i := 0; i < n; i++ {
		if i == 9 {
			panic(i)
		}
	}
	return n
}

func deferredPanicIsNotACall(x int) int {
	defer panic(x)
	return x
}

func declarations(x int) int {
	const k = 3
	type t int
	var y t = t(x) + k
	var a, b = 1, 2
	return int(y) + a + b
}

func sends(c chan int, x int) {
	c <- x
	x++
	if x > 2 {
		c <- x
	}
}

func fallsOffEnd(x int) {
	if x > 0 {
		println(x)
	}
}
