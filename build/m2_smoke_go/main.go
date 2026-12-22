// The image check's program (build/m2_qualify_go.py smoke). It is built, never run.
package main

import "fmt"

func add(a, b int) int { return a + b }

func pick(v []int) int {
	best := 0
	for _, x := range v {
		if x > best {
			best = x
		}
	}
	return best
}

func main() {
	fmt.Println(add(pick([]int{3, 1, 2}), 1))
}
