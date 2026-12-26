package atomdb

import (
	"errors"
	"path/filepath"
	"reflect"
	"testing"
)

func TestRealEncryptedCRUDAndSavepoint(t *testing.T) {
	p := filepath.Join(t.TempDir(), "sdk.atomdb")
	password := []byte("fixture developer password")
	d, err := Open(p, Options{Create: true, Password: password, Journaled: true})
	if err != nil {
		t.Fatal(err)
	}
	must := func(e error) {
		if e != nil {
			t.Fatal(e)
		}
	}
	must(d.Execute("CREATE TABLE items (id UNSIGNED PRIMARY KEY, word TEXT, qty INTEGER, blob BLOB)", nil, nil))
	must(d.Execute("INSERT INTO items VALUES(?,?,?,?)", []any{uint64(1), "မြန်မာ", int64(8), []byte{0, 255}}, nil))
	must(d.Execute("BEGIN; SAVEPOINT p; UPDATE items SET qty=99 WHERE id=1; ROLLBACK TO p; UPDATE items SET qty=9 WHERE id=1; COMMIT;", nil, nil))
	var rows [][]any
	must(d.ReadOnly("SELECT word,qty,blob FROM items WHERE id=?", []any{uint64(1)}, func(e Event) error {
		if e.Kind == 2 {
			rows = append(rows, e.Values)
		}
		return nil
	}))
	if !reflect.DeepEqual(rows, [][]any{{"မြန်မာ", int64(9), []byte{0, 255}}}) {
		t.Fatal(rows)
	}
	if d.ReadOnly("DELETE FROM items WHERE id=1", nil, nil) == nil {
		t.Fatal("read-only bypass")
	}
	err = d.Execute("UPDATE items SET qty=10 WHERE id=1", nil, func(e Event) error {
		if e.Kind == 3 {
			return errors.New("cancel")
		}
		return nil
	})
	if err == nil {
		t.Fatal("cancel should fail")
	}
	must(d.Close())
	if _, err := Open(p, Options{Password: []byte("wrong password")}); err == nil {
		t.Fatal("wrong password accepted")
	}
	d, err = Open(p, Options{Password: password})
	must(err)
	defer d.Close()
	rows = nil
	must(d.ReadOnly("SELECT qty FROM items", nil, func(e Event) error {
		if e.Kind == 2 {
			rows = append(rows, e.Values)
		}
		return nil
	}))
	if !reflect.DeepEqual(rows, [][]any{{int64(9)}}) {
		t.Fatal(rows)
	}
	a, b, err := d.Check()
	must(err)
	if a != 1 || b != 1 {
		t.Fatal(a, b)
	}
	must(d.Execute("DELETE FROM items WHERE id=?", []any{uint64(1)}, nil))
	_, b, err = d.Check()
	must(err)
	if b != 0 {
		t.Fatal(b)
	}
}
