package atomdb

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestAdaptivePQCompression(t *testing.T) {
	if PqCompressionCapability() != 1 {
		if os.Getenv("ATOMDB_REQUIRE_ADAPTIVE_COMPRESSION") == "1" {
			t.Fatal("adaptive PQ native capability missing")
		}
		t.Skip("optional adaptive PQ feature unavailable")
	}
	owner, err := GeneratePqOwner()
	if err != nil {
		t.Fatal(err)
	}
	defer owner.Close()
	p := filepath.Join(t.TempDir(), "compressed")
	db, err := CreatePqOnlyCompressed(p, owner.PublicKey)
	if err != nil {
		t.Fatal(err)
	}
	must := func(e error) {
		t.Helper()
		if e != nil {
			t.Fatal(e)
		}
	}
	value := strings.Repeat("မြန်မာ test ", 1000)
	must(db.Execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT NOT NULL)", nil, nil))
	must(db.Execute("INSERT INTO t VALUES(?,?)", []any{uint64(1), value}, nil))
	anchor, err := db.CaptureRollbackAnchor()
	must(err)
	must(db.Close())
	db, err = OpenPqOnly(p, owner, anchor)
	must(err)
	defer db.Close()
	var rows [][]any
	must(db.ReadOnly("SELECT v FROM t WHERE id=1", nil, func(e Event) error {
		if e.Kind == 2 {
			rows = append(rows, e.Values)
		}
		return nil
	}))
	if len(rows) != 1 || len(rows[0]) != 1 || rows[0][0] != value {
		t.Fatal("exact compressed row mismatch")
	}
}
