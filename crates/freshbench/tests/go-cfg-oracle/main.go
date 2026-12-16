// Optional test oracle only. Never used to build benchmark truth.
//
// For every function declaration and literal of one Go file it writes the raw
// block graph of golang.org/x/tools/go/cfg, in FreshBench's node numbering:
// 0 is the entry, 1 the exit, block i of go/cfg is i+2. A live block with no
// successor (a return, a call that does not return, the end of the body) goes
// to the exit. A block is "full" when it holds a node or decides between two
// successors; an empty block with one successor is a pass-through. The Rust
// test normalises this graph with FreshBench's own basic-block rule
// (go_cfg::normalize) and compares the result with go_cfg::build for
// isomorphism.
//
// go/cfg makes a body's implicit return explicit: it appends a ReturnStmt that
// is not in the source to the block that falls off the end. FreshBench's
// reference, in C, C++ and Go alike, has no node for an implicit return (the
// path goes straight to the exit), so that synthetic statement is not counted
// as a node here. Every ReturnStmt the source writes is.
//
// The file is type-checked with go/types. A call is a call to the predeclared
// panic only when its callee resolves to the universe's panic: that is the
// "independently resolved" set go_cfg::build takes, and go/cfg's mayReturn is
// false exactly for those calls.
package main

import (
	"encoding/json"
	"go/ast"
	"go/parser"
	"go/token"
	"go/types"
	"os"

	"golang.org/x/tools/go/cfg"
)

type block struct {
	Full  bool  `json:"full"`
	Succs []int `json:"succs"`
}

type definition struct {
	Start  int     `json:"start"`
	Blocks []block `json:"blocks"`
}

type output struct {
	// byte offsets of the calls whose callee is the predeclared panic
	Panics      []int        `json:"panics"`
	Definitions []definition `json:"definitions"`
}

func callee(call *ast.CallExpr) ast.Expr {
	f := call.Fun
	for {
		p, ok := f.(*ast.ParenExpr)
		if !ok {
			return f
		}
		f = p.X
	}
}

func main() {
	fs := token.NewFileSet()
	f, err := parser.ParseFile(fs, os.Args[1], nil, parser.AllErrors)
	if err != nil {
		panic(err)
	}
	info := &types.Info{Uses: map[*ast.Ident]types.Object{}}
	if _, err := (&types.Config{}).Check("p", fs, []*ast.File{f}, info); err != nil {
		panic(err)
	}
	builtinPanic := types.Universe.Lookup("panic")
	isPanic := func(call *ast.CallExpr) bool {
		id, ok := callee(call).(*ast.Ident)
		return ok && info.Uses[id] == builtinPanic
	}
	out := output{Panics: []int{}, Definitions: []definition{}}
	ast.Inspect(f, func(n ast.Node) bool {
		if call, ok := n.(*ast.CallExpr); ok && isPanic(call) {
			out.Panics = append(out.Panics, fs.Position(call.Pos()).Offset)
		}
		var body *ast.BlockStmt
		switch d := n.(type) {
		case *ast.FuncDecl:
			body = d.Body
		case *ast.FuncLit:
			body = d.Body
		}
		if body == nil {
			return true
		}
		written := map[ast.Node]bool{}
		ast.Inspect(body, func(m ast.Node) bool {
			if r, ok := m.(*ast.ReturnStmt); ok {
				written[r] = true
			}
			return true
		})
		g := cfg.New(body, func(call *ast.CallExpr) bool { return !isPanic(call) })
		blocks := []block{{Full: true, Succs: []int{2}}, {Full: true, Succs: []int{}}}
		for _, b := range g.Blocks {
			succs := []int{}
			if b.Live {
				for _, s := range b.Succs {
					succs = append(succs, int(s.Index)+2)
				}
				if len(succs) == 0 {
					succs = append(succs, 1)
				}
			}
			nodes := 0
			for _, m := range b.Nodes {
				if _, ret := m.(*ast.ReturnStmt); ret && !written[m] {
					continue // the implicit return go/cfg synthesises
				}
				nodes++
			}
			blocks = append(blocks, block{Full: nodes > 0 || len(b.Succs) >= 2, Succs: succs})
		}
		out.Definitions = append(out.Definitions, definition{fs.Position(n.Pos()).Offset, blocks})
		return true
	})
	if err := json.NewEncoder(os.Stdout).Encode(out); err != nil {
		panic(err)
	}
}
