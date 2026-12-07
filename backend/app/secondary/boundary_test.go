package secondary

import (
	"go/ast"
	"go/parser"
	"go/token"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
)

const module = "github.com/jptrs93/opsagent/backend/"

// The core holds no code that programs or reads the machine, and the
// reconciler reaches neither the core, the primary nor the projection tree:
// the two meet through the messages of the node contract
// (api-contract/model_node_contract.proto) and the interfaces the wiring
// hands the reconciler.
func TestTheCoreAndTheReconcilerMeetThroughTheContractAlone(t *testing.T) {
	for _, dir := range []string{"core", "core/localinputs"} {
		for _, imported := range imports(t, dir) {
			for _, refused := range []string{"lib/engine", "lib/network", "lib/netaudit", "lib/wgkey", "lib/nodecapacity", "app/netproxy", "app/secondary/reconciler"} {
				if imported == module+refused || strings.HasPrefix(imported, module+refused+"/") {
					t.Errorf("package %s imports %s", dir, imported)
				}
			}
		}
	}
	for _, imported := range imports(t, "reconciler") {
		for _, refused := range []string{"app/secondary/core", "storage/secondarydb", "lib/projection", "lib/inproc", "lib/log/logmanager", "lib/chunkarchive", "lib/metrics/metricstore"} {
			if imported == module+refused || strings.HasPrefix(imported, module+refused+"/") {
				t.Errorf("package reconciler imports %s", imported)
			}
		}
	}
	for _, name := range selectors(t, "reconciler", "apigen") {
		if strings.HasSuffix(name, "Capi") {
			t.Errorf("package reconciler reaches the primary with apigen.%s", name)
		}
	}
}

func files(t *testing.T, dir string) []*ast.File {
	t.Helper()
	paths, err := filepath.Glob(filepath.Join(dir, "*.go"))
	if err != nil {
		t.Fatal(err)
	}
	var out []*ast.File
	for _, path := range paths {
		if strings.HasSuffix(path, "_test.go") {
			continue
		}
		f, err := parser.ParseFile(token.NewFileSet(), path, nil, parser.SkipObjectResolution)
		if err != nil {
			t.Fatal(err)
		}
		out = append(out, f)
	}
	if len(out) == 0 {
		t.Fatalf("no Go files in %s", dir)
	}
	return out
}

func imports(t *testing.T, dir string) []string {
	t.Helper()
	var out []string
	for _, f := range files(t, dir) {
		for _, spec := range f.Imports {
			path, err := strconv.Unquote(spec.Path.Value)
			if err != nil {
				t.Fatal(err)
			}
			out = append(out, path)
		}
	}
	return out
}

// selectors lists the names a package selects from the package it imports
// under the given name.
func selectors(t *testing.T, dir, pkg string) []string {
	t.Helper()
	var out []string
	for _, f := range files(t, dir) {
		ast.Inspect(f, func(n ast.Node) bool {
			if sel, ok := n.(*ast.SelectorExpr); ok {
				if id, ok := sel.X.(*ast.Ident); ok && id.Name == pkg {
					out = append(out, sel.Sel.Name)
				}
			}
			return true
		})
	}
	return out
}
