// goprobe: source CFGs of Go functions via go/parser + golang.org/x/tools/go/cfg, and the function
// table of a (stripped) Go ELF via debug/gosym. Scratch code for the multi-language RFC.
//
//	goprobe src <dir>        JSON: every FuncDecl/FuncLit with CFG block counts and feature counts
//	goprobe pclntab <elf>    JSON: functions recovered from .gopclntab alone
package main

import (
	"debug/elf"
	"debug/gosym"
	"encoding/json"
	"fmt"
	"go/ast"
	"go/parser"
	"go/token"
	"os"
	"path/filepath"
	"strings"

	"golang.org/x/tools/go/cfg"
)

// G is the FreshBench-shaped graph: ENTRY first, one EXIT, empty pass-through blocks and straight chains removed.
type G struct {
	Labels []string
	Edges  [][2]int
}

func norm(g *cfg.CFG) *G {
	n := len(g.Blocks)
	succ := make([]map[int]bool, n)
	empty := make([]bool, n)
	for i, b := range g.Blocks {
		succ[i] = map[int]bool{}
		if !b.Live {
			continue
		}
		empty[i] = len(b.Nodes) == 0
		for _, s := range b.Succs {
			if s.Live {
				succ[i][int(s.Index)] = true
			}
		}
	}
	// bypass empty single-successor blocks
	for changed, it := true, 0; changed && it < 10000; it++ {
		changed = false
		for a := range succ {
			for t := range succ[a] {
				if t != 0 && t != a && empty[t] && len(succ[t]) == 1 {
					for u := range succ[t] {
						delete(succ[a], t)
						succ[a][u] = true
						changed = true
					}
				}
			}
		}
	}
	// reachable from entry
	reach := map[int]bool{0: true}
	stack := []int{0}
	for len(stack) > 0 {
		a := stack[len(stack)-1]
		stack = stack[:len(stack)-1]
		for t := range succ[a] {
			if !reach[t] {
				reach[t] = true
				stack = append(stack, t)
			}
		}
	}
	// merge straight chains
	for changed := true; changed; {
		changed = false
		preds := map[int]int{}
		for a := range reach {
			for t := range succ[a] {
				preds[t]++
			}
		}
		for a := range reach {
			if len(succ[a]) != 1 {
				continue
			}
			for b := range succ[a] {
				if b != a && b != 0 && preds[b] == 1 {
					succ[a] = succ[b]
					delete(reach, b)
					changed = true
				}
				break
			}
			if changed {
				break
			}
		}
	}
	idx := map[int]int{}
	order := []int{}
	for i := 0; i < n; i++ {
		if reach[i] {
			idx[i] = len(order)
			order = append(order, i)
		}
	}
	out := &G{}
	exit := len(order)
	for k := range order {
		if k == 0 {
			out.Labels = append(out.Labels, "Entry")
		} else {
			out.Labels = append(out.Labels, "Block")
		}
	}
	out.Labels = append(out.Labels, "Exit")
	for _, a := range order {
		if len(succ[a]) == 0 {
			out.Edges = append(out.Edges, [2]int{idx[a], exit})
		}
		for t := range succ[a] {
			if reach[t] {
				out.Edges = append(out.Edges, [2]int{idx[a], idx[t]})
			}
		}
	}
	return out
}

type fn struct {
	File, Name, Kind                       string
	Line, EndLine, Blocks, Live, Edges     int
	Graph                                  *G
	Defer, Go, Select, Panic, Recover, Rng int
	TypeSwitch, Labeled, Goto, FuncLits    int
}

func recvName(e ast.Expr) string {
	switch t := e.(type) {
	case *ast.StarExpr:
		return "(*" + recvName(t.X) + ")"
	case *ast.Ident:
		return t.Name
	case *ast.IndexExpr:
		return recvName(t.X)
	case *ast.IndexListExpr:
		return recvName(t.X)
	}
	return "?"
}

func analyse(fset *token.FileSet, file, name, kind string, body *ast.BlockStmt, pos token.Pos) fn {
	f := fn{File: filepath.Base(file), Name: name, Kind: kind, Line: fset.Position(pos).Line, EndLine: fset.Position(body.End()).Line}
	mayReturn := func(call *ast.CallExpr) bool {
		if id, ok := call.Fun.(*ast.Ident); ok && id.Name == "panic" {
			return false
		}
		return true
	}
	g := cfg.New(body, mayReturn)
	f.Blocks = len(g.Blocks)
	f.Graph = norm(g)
	for _, b := range g.Blocks {
		if b.Live {
			f.Live++
		}
		f.Edges += len(b.Succs)
	}
	ast.Inspect(body, func(n ast.Node) bool {
		switch x := n.(type) {
		case *ast.DeferStmt:
			f.Defer++
		case *ast.GoStmt:
			f.Go++
		case *ast.SelectStmt:
			f.Select++
		case *ast.TypeSwitchStmt:
			f.TypeSwitch++
		case *ast.RangeStmt:
			f.Rng++
		case *ast.LabeledStmt:
			f.Labeled++
		case *ast.BranchStmt:
			if x.Tok == token.GOTO {
				f.Goto++
			}
		case *ast.FuncLit:
			f.FuncLits++
		case *ast.CallExpr:
			if id, ok := x.Fun.(*ast.Ident); ok {
				if id.Name == "panic" {
					f.Panic++
				}
				if id.Name == "recover" {
					f.Recover++
				}
			}
		}
		return true
	})
	return f
}

func src(dir string) {
	fset := token.NewFileSet()
	matches, _ := filepath.Glob(filepath.Join(dir, "*.go"))
	var out []fn
	files, parseErrs := 0, 0
	for _, m := range matches {
		if strings.HasSuffix(m, "_test.go") {
			continue
		}
		f, err := parser.ParseFile(fset, m, nil, 0)
		if err != nil {
			parseErrs++
			continue
		}
		files++
		for _, d := range f.Decls {
			fd, ok := d.(*ast.FuncDecl)
			if !ok || fd.Body == nil {
				continue
			}
			name := fd.Name.Name
			if fd.Recv != nil && len(fd.Recv.List) > 0 {
				name = recvName(fd.Recv.List[0].Type) + "." + name
			}
			out = append(out, analyse(fset, m, name, "decl", fd.Body, fd.Pos()))
			n := 0
			ast.Inspect(fd.Body, func(x ast.Node) bool {
				if fl, ok := x.(*ast.FuncLit); ok {
					n++
					out = append(out, analyse(fset, m, fmt.Sprintf("%s.func%d", name, n), "funclit", fl.Body, fl.Pos()))
				}
				return true
			})
		}
	}
	json.NewEncoder(os.Stdout).Encode(map[string]any{"files": files, "parse_errors": parseErrs, "functions": out})
}

func pcln(path string) {
	f, err := elf.Open(path)
	if err != nil {
		panic(err)
	}
	sec := f.Section(".gopclntab")
	if sec == nil {
		json.NewEncoder(os.Stdout).Encode(map[string]any{"error": "no .gopclntab"})
		return
	}
	pdata, _ := sec.Data()
	text := f.Section(".text")
	tab, err := gosym.NewTable(nil, gosym.NewLineTable(pdata, text.Addr))
	if err != nil {
		panic(err)
	}
	var names []string
	for _, fn := range tab.Funcs {
		names = append(names, fn.Name)
	}
	_, hasSym := map[bool]bool{f.Section(".symtab") != nil: true}[true]
	json.NewEncoder(os.Stdout).Encode(map[string]any{"has_symtab": hasSym, "has_debug_info": f.Section(".debug_info") != nil, "pclntab_funcs": len(tab.Funcs), "names": names})
}

func main() {
	switch os.Args[1] {
	case "src":
		src(os.Args[2])
	case "pclntab":
		pcln(os.Args[2])
	}
}
