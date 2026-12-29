package atomdb

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
)

func TestMandatoryPqOwnerAndAtomicBatch(t *testing.T) {
	if PqOwnerCapability()&2 == 0 {
		if _, err := GeneratePqOwner(); err == nil {
			t.Fatal("non-PQ native accepted owner generation")
		}
		t.Skip("native library lacks optional PQ feature")
	}
	p := filepath.Join(t.TempDir(), "pq.atomdb")
	must := func(e error) {
		t.Helper()
		if e != nil {
			t.Fatal(e)
		}
	}
	owner, e := GeneratePqOwner()
	must(e)
	defer owner.Close()
	next, e := GeneratePqOwner()
	must(e)
	defer next.Close()
	db, e := CreatePqOnly(p, owner.PublicKey)
	must(e)
	must(db.Execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT)", nil, nil))
	old, e := db.NativeGeneration()
	must(e)
	must(db.ExecuteAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)", []any{uint64(1), "မြန်မာ", uint64(2), "🔐"}, nil))
	g, e := db.NativeGeneration()
	must(e)
	if g != old+1 {
		t.Fatal("not one physical generation")
	}
	if db.ExecuteAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)", []any{uint64(3), "third", uint64(1), "duplicate"}, nil) == nil {
		t.Fatal("partial batch accepted")
	}
	a, e := db.CaptureRollbackAnchor()
	must(e)
	must(db.Close())
	b, e := os.ReadFile(p)
	must(e)
	if !bytes.Equal(b[:8], []byte("ATOMENC3")) {
		t.Fatal("wrong file format")
	}
	if d, e := Open(p, Options{Password: []byte("wrong")}); e == nil {
		d.Close()
		t.Fatal("password fallback")
	}
	if d, e := OpenPqOnly(p, next, a); e == nil {
		d.Close()
		t.Fatal("incorrect owner")
	}
	db, e = OpenPqOnly(p, owner, a)
	must(e)
	n, e := db.RotatePqOwner(next.PublicKey)
	must(e)
	if n != 1 {
		t.Fatal(n)
	}
	newer, e := db.CaptureRollbackAnchor()
	must(e)
	must(db.Close())
	if d, e := OpenPqOnly(p, owner, newer); e == nil {
		d.Close()
		t.Fatal("old owner")
	}
	if d, e := OpenPqOnly(p, next, a); e == nil {
		d.Close()
		t.Fatal("old anchor")
	}
	db, e = OpenPqOnly(p, next, newer)
	must(e)
	defer db.Close()
	tables, rows, e := db.Check()
	must(e)
	if tables != 1 || rows != 2 {
		t.Fatal(tables, rows)
	}
	copyPath := filepath.Join(t.TempDir(), "fresh.atomdb")
	before, e := db.CaptureRollbackAnchor()
	must(e)
	anchor2, e := db.FreshPqCopy(copyPath, owner)
	must(e)
	after, e := db.CaptureRollbackAnchor()
	must(e)
	if !bytes.Equal(before, after) {
		t.Fatal("source modified")
	}
	if _, e := db.FreshPqCopy(copyPath, owner); e == nil {
		t.Fatal("clobbered existing file")
	}
	copied, e := OpenPqOnly(copyPath, owner, anchor2)
	must(e)
	defer copied.Close()
	tables, rows, e = copied.Check()
	must(e)
	if tables != 1 || rows != 2 {
		t.Fatal(tables, rows)
	}
}
