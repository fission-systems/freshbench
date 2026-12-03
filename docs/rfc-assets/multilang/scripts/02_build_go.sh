#!/bin/sh
# Host (macOS) cross-build of the Go probe to linux/arm64 ELF. Go needs no sysroot.
# Project: tidwall/gjson (MIT) + a small driver that calls its public API.
set -eu
P=${1:-/tmp/fbwork/langprobe}
export GOCACHE=$P/go-cache GOMODCACHE=$P/go-mod GOFLAGS=-modcacherw GOOS=linux GOARCH=arm64 CGO_ENABLED=0
mkdir -p $P/work/godriver && cd $P/work/godriver
if [ ! -f go.mod ]; then
  go mod init godriver >/dev/null 2>&1
  cat > main.go <<'G'
package main

import (
	"fmt"
	"os"

	"github.com/tidwall/gjson"
)

func main() {
	js := `{"a":{"b":[1,2,{"c":"x"}]},"n":3.5,"s":"héllo"}`
	if len(os.Args) > 1 {
		js = os.Args[1]
	}
	r := gjson.Get(js, "a.b.#(c==\"x\").c")
	fmt.Println(r.String(), gjson.Valid(js), gjson.Parse(js).Map()["n"].Float())
	gjson.Parse(js).ForEach(func(k, v gjson.Result) bool { fmt.Println(k, v.Type); return true })
	fmt.Println(gjson.GetMany(js, "a", "n", "s"), gjson.Get(js, "a.b|@reverse"))
}
G
  go get github.com/tidwall/gjson@latest >/dev/null 2>&1
fi
go list -m -json github.com/tidwall/gjson | grep -E '"(Version|Dir)"'
go build -gcflags='all=-N -l' -o ../go-O0 .          # debug-ish: no optimisation, no inlining
go build -o ../go-def .                              # default gc (-O, inlining on)
go build -ldflags='-s -w' -o ../go-def.sw .         # -s -w: symbol table + DWARF dropped, pclntab stays
go build -gcflags='all=-N -l' -ldflags='-s -w' -o ../go-O0.sw .
ls -la ../go-*
