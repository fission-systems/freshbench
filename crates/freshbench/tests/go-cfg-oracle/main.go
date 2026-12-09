// Optional test oracle only. Never used to build benchmark truth.
package main

import (
	"encoding/json"
	"go/ast"
	"go/parser"
	"go/token"
	"os"

	"golang.org/x/tools/go/cfg"
)

type definition struct {
	Start int `json:"start"`
	Nodes int `json:"nodes"`
	Edges int `json:"edges"`
}

// Compare only acyclic, simple functions for which go/cfg and FreshBench
// have the same reference policy. go/cfg does not lower short-circuit
// expressions, so those stay golden tests in the Rust scorer.
func shape(g *cfg.CFG) (int, int) {
	exit := len(g.Blocks)
	succ := map[int]map[int]bool{exit: {}}
	for i, b := range g.Blocks {
		if !b.Live {
			continue
		}
		succ[i] = map[int]bool{}
		for _, s := range b.Succs {
			if s.Live {
				succ[i][int(s.Index)] = true
			}
		}
		if len(b.Succs) == 0 {
			succ[i][exit] = true
		}
	}
	// Coalesce singleton empty pass-through blocks and basic-block chains.
	for {
		changed := false
		for i, edges := range succ {
			if i == 0 || i == exit || len(g.Blocks[i].Nodes) != 0 || len(edges) != 1 {
				continue
			}
			for target := range edges {
				if target == i {
					continue
				}
				for _, e := range succ {
					if e[i] {
						delete(e, i)
						e[target] = true
					}
				}
				delete(succ, i)
				changed = true
			}
			if changed {
				break
			}
		}
		if !changed {
			break
		}
	}
	for {
		preds := map[int]int{}
		for _, edges := range succ {
			for j := range edges {
				preds[j]++
			}
		}
		changed := false
		for i, edges := range succ {
			if len(edges) != 1 {
				continue
			}
			for j := range edges {
				if j != 0 && j != exit && j != i && preds[j] == 1 {
					succ[i] = succ[j]
					delete(succ, j)
					changed = true
				}
			}
			if changed {
				break
			}
		}
		if !changed {
			break
		}
	}
	n := 0
	for _, edges := range succ {
		n += len(edges)
	}
	return len(succ), n
}

func main() {
	fs := token.NewFileSet()
	f, err := parser.ParseFile(fs, os.Args[1], nil, parser.AllErrors)
	if err != nil {
		panic(err)
	}
	out := []definition{}
	ast.Inspect(f, func(n ast.Node) bool {
		var body *ast.BlockStmt
		switch d := n.(type) {
		case *ast.FuncDecl:
			body = d.Body
		case *ast.FuncLit:
			body = d.Body
		}
		if body != nil {
			nodes, edges := shape(cfg.New(body, func(*ast.CallExpr) bool { return true }))
			out = append(out, definition{fs.Position(n.Pos()).Offset, nodes, edges})
		}
		return true
	})
	if err := json.NewEncoder(os.Stdout).Encode(out); err != nil {
		panic(err)
	}
}
