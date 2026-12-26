package atomdb

import (
	"encoding/hex"
	"os"
	"reflect"
	"testing"
)

func TestRemoteStrictKeyLogin(t *testing.T) {
	addr := os.Getenv("ATOMDB_QA_ADDR")
	if addr == "" {
		t.Skip("local strict TLS fixture not configured")
	}
	load := func(name string) []byte {
		b, e := os.ReadFile(os.Getenv(name))
		if e != nil {
			t.Fatal(e)
		}
		return b
	}
	id, e := hex.DecodeString(os.Getenv("ATOMDB_QA_ID"))
	if e != nil {
		t.Fatal(e)
	}
	opts := RemoteOptions{Address: addr, Hostname: "localhost", CAFile: os.Getenv("ATOMDB_QA_CA"), Username: "owner", Password: load("ATOMDB_QA_OWNER_PW"), DatabaseIdentity: id, PrivateKeyDER: load("ATOMDB_QA_OWNER_KEY")}
	d, e := ConnectRemote(opts)
	if e != nil {
		t.Fatal(e)
	}
	defer d.Close()
	if e = d.Execute("INSERT INTO items VALUES(?,?)", []any{uint64(7), "Go မြန်မာ"}, nil); e != nil {
		t.Fatal(e)
	}
	var got [][]any
	if e = d.ReadOnly("SELECT label FROM items WHERE id=?", []any{uint64(7)}, func(ev Event) error {
		if ev.Kind == 2 {
			got = append(got, ev.Values)
		}
		return nil
	}); e != nil {
		t.Fatal(e)
	}
	if !reflect.DeepEqual(got, [][]any{{"Go မြန်မာ"}}) {
		t.Fatal(got)
	}
	if d.ReadOnly("DELETE FROM items WHERE id=7", nil, nil) == nil {
		t.Fatal("read-only bypass")
	}
	opts.Username = "reader"
	opts.Password = load("ATOMDB_QA_READER_PW")
	opts.PrivateKeyDER = load("ATOMDB_QA_READER_KEY")
	r, e := ConnectRemote(opts)
	if e != nil {
		t.Fatal(e)
	}
	defer r.Close()
	if r.Execute("DELETE FROM items WHERE id=7", nil, nil) == nil {
		t.Fatal("reader write permitted")
	}
	if r.ReadOnly("SELECT label FROM secret", nil, nil) == nil {
		t.Fatal("private table exposed")
	}
	got = nil
	if e = r.ReadOnly("SELECT label FROM items WHERE id=7", nil, func(ev Event) error {
		if ev.Kind == 2 {
			got = append(got, ev.Values)
		}
		return nil
	}); e != nil {
		t.Fatal(e)
	}
	if !reflect.DeepEqual(got, [][]any{{"Go မြန်မာ"}}) {
		t.Fatal(got)
	}
}
