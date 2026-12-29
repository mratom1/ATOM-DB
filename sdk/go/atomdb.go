// Package atomdb is the synchronous embedded and remote Go SDK for the native ATOM DB engine.
package atomdb

/*
#cgo CFLAGS: -I${SRCDIR}/../../include
#cgo LDFLAGS: -latomdb
#include "bridge.h"
*/
import "C"
import (
	"errors"
	"fmt"
	"math"
	"runtime"
	"runtime/cgo"
	"sync"
	"unsafe"
)

type Options struct {
	Create    bool
	Password  []byte
	Key       []byte
	Journaled bool
}
type DB struct {
	mu     sync.Mutex
	h      C.atomdb_handle
	remote bool
}
type Event struct {
	Kind     uint32
	Values   []any
	Affected uint64
}
type Error struct {
	Status  int32
	Message string
}

func (e *Error) Error() string { return fmt.Sprintf("ATOM DB %d: %s", e.Status, e.Message) }
func nativeError(rc C.int32_t) error {
	if rc == 0 {
		return nil
	}
	n := C.atomdb_last_error(nil, 0)
	if n == 0 || n > 65536 {
		return &Error{int32(rc), "native operation failed"}
	}
	b := make([]byte, int(n))
	C.atomdb_last_error((*C.uint8_t)(unsafe.Pointer(&b[0])), n)
	return &Error{int32(rc), string(b[:len(b)-1])}
}
func Open(path string, options Options) (*DB, error) {
	if path == "" || len(path) > 32768 {
		return nil, errors.New("invalid database path")
	}
	if len(options.Password) > 1024 || len(options.Key) != 0 && len(options.Key) != 32 || len(options.Key) > 0 && len(options.Password) == 0 {
		return nil, errors.New("invalid encryption credentials")
	}
	if options.Journaled && len(options.Password) == 0 {
		return nil, errors.New("journal requires encryption")
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if C.atomdb_abi_version() != 1 {
		return nil, errors.New("unsupported ATOM DB ABI")
	}
	p := C.CBytes([]byte(path))
	defer C.free(p)
	var pw, k unsafe.Pointer
	if len(options.Password) > 0 {
		pw = C.CBytes(options.Password)
		defer func() { C.atomdb_go_wipe(pw, C.size_t(len(options.Password))); C.free(pw) }()
	}
	if len(options.Key) > 0 {
		k = C.CBytes(options.Key)
		defer func() { C.atomdb_go_wipe(k, C.size_t(len(options.Key))); C.free(k) }()
	}
	flags := C.uint32_t(C.ATOMDB_RELATIONAL)
	if options.Create {
		flags |= C.ATOMDB_CREATE
	}
	if len(options.Password) > 0 {
		flags |= C.ATOMDB_ENCRYPTED
	}
	if options.Journaled {
		flags |= C.ATOMDB_JOURNALED
	}
	var h C.atomdb_handle
	if err := nativeError(C.atomdb_open((*C.uint8_t)(p), C.size_t(len(path)), flags, 0, (*C.uint8_t)(pw), C.size_t(len(options.Password)), (*C.uint8_t)(k), C.size_t(len(options.Key)), &h)); err != nil {
		return nil, err
	}
	return &DB{h: h}, nil
}

// RemoteOptions describes client-local credentials. The private DER never
// travels over the wire. By default the native library must use strict hybrid TLS.
type RemoteOptions struct {
	Address           string
	Hostname          string
	CAFile            string
	Username          string
	Password          []byte
	DatabaseIdentity  []byte
	PrivateKeyDER     []byte
	AllowClassicalTLS bool
	TimeoutMS         uint32
}

func ConnectRemote(o RemoteOptions) (*DB, error) {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if C.atomdb_abi_version() != 1 {
		return nil, errors.New("unsupported ATOM DB ABI")
	}
	cap := C.atomdb_remote_capability()
	if cap == 0 || (!o.AllowClassicalTLS && cap != 2) {
		return nil, errors.New("strict hybrid TLS native library required")
	}
	if len(o.Password) == 0 || len(o.Password) > 1024 || (len(o.DatabaseIdentity) > 0) != (len(o.PrivateKeyDER) > 0) || (len(o.DatabaseIdentity) > 0 && len(o.DatabaseIdentity) != 16) || len(o.PrivateKeyDER) > 16384 {
		return nil, errors.New("invalid remote credentials")
	}
	if o.TimeoutMS == 0 {
		o.TimeoutMS = 10000
	}
	parts := [][]byte{[]byte(o.Address), []byte(o.Hostname), []byte(o.CAFile), []byte(o.Username), o.Password, o.DatabaseIdentity, o.PrivateKeyDER}
	pointers := make([]unsafe.Pointer, len(parts))
	defer func() {
		for i, p := range pointers {
			if p != nil {
				if i == 4 || i == 6 {
					C.atomdb_go_wipe(p, C.size_t(len(parts[i])))
				}
				C.free(p)
			}
		}
	}()
	for i, b := range parts {
		if len(b) > 0 {
			pointers[i] = C.CBytes(b)
		}
	}
	ptr := func(i int) *C.uint8_t { return (*C.uint8_t)(pointers[i]) }
	n := func(i int) C.size_t { return C.size_t(len(parts[i])) }
	var h C.atomdb_handle
	rc := C.atomdb_remote_open(ptr(0), n(0), ptr(1), n(1), ptr(2), n(2), ptr(3), n(3), ptr(4), n(4), ptr(5), n(5), ptr(6), n(6), C.uint32_t(o.TimeoutMS), &h)
	if err := nativeError(rc); err != nil {
		return nil, err
	}
	return &DB{h: h, remote: true}, nil
}

// Close cannot be called from a query callback. Concurrent operations return Busy.
func (d *DB) Close() error {
	if !d.mu.TryLock() {
		return &Error{int32(C.ATOMDB_BUSY), "database operation in progress"}
	}
	defer d.mu.Unlock()
	if d.h == 0 {
		return nil
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if err := nativeError(C.atomdb_close(d.h)); err != nil {
		return err
	}
	d.h = 0
	return nil
}
func (d *DB) Check() (uint64, uint64, error) {
	if !d.mu.TryLock() {
		return 0, 0, &Error{int32(C.ATOMDB_BUSY), "database operation in progress"}
	}
	defer d.mu.Unlock()
	if d.h == 0 {
		return 0, 0, errors.New("closed database")
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	var t, r C.uint64_t
	err := nativeError(C.atomdb_check(d.h, &t, &r))
	return uint64(t), uint64(r), err
}

type visitor struct {
	fn  func(Event) error
	err error
}

//export atomdbGoEvent
func atomdbGoEvent(handle C.uintptr_t, p *C.atomdb_event) (ret C.int32_t) {
	v := cgo.Handle(handle).Value().(*visitor)
	defer func() {
		if r := recover(); r != nil {
			v.err = errors.New("query callback panicked")
			ret = 1
		}
	}()
	if p != nil && p.kind == C.ATOMDB_TRANSACTION {
		return 0
	} // successful return is the transaction outcome
	if p == nil || p.count > 1024 {
		v.err = errors.New("invalid native result")
		return 1
	}
	e := Event{Kind: uint32(p.kind), Affected: uint64(p.affected)}
	if p.count > 0 {
		for _, x := range unsafe.Slice(p.values, int(p.count)) {
			var y any
			switch x.tag {
			case C.ATOMDB_NULL:
				y = nil
			case C.ATOMDB_INTEGER:
				y = int64(x.integer)
			case C.ATOMDB_UNSIGNED:
				y = uint64(x.unsigned_value)
			case C.ATOMDB_REAL:
				y = float64(x.real)
			case C.ATOMDB_BOOLEAN:
				y = x.unsigned_value != 0
			case C.ATOMDB_TEXT, C.ATOMDB_BLOB:
				if x.len > 16*1024*1024 {
					v.err = errors.New("native result too large")
					return 1
				}
				b := []byte{}
				if x.len > 0 {
					b = C.GoBytes(unsafe.Pointer(x.bytes), C.int(x.len))
				}
				if x.tag == C.ATOMDB_TEXT {
					y = string(b)
				} else {
					y = b
				}
			default:
				v.err = errors.New("unsupported native result type")
				return 1
			}
			e.Values = append(e.Values, y)
		}
	}
	if err := v.fn(e); err != nil {
		v.err = err
		return 1
	}
	return 0
}

// Execute runs a prepared statement when parameters are provided, otherwise
// an atomic SQL script. Results are streamed; callback errors cancel before
// commit. Final transaction event is informational and cannot undo a commit.
func (d *DB) Execute(sql string, params []any, visit func(Event) error) error {
	return d.execute(sql, params, visit, false, 1000, 4*1024*1024, false)
}

// ReadOnly runs a single native parsed read-only statement.
func (d *DB) ReadOnly(sql string, params []any, visit func(Event) error) error {
	return d.execute(sql, params, visit, true, 1000, 4*1024*1024, false)
}

// ExecuteBounded executes with custom remote row and byte limits; local calls
// remain streaming, subject to the native local operator bounds.
func (d *DB) ExecuteBounded(sql string, params []any, visit func(Event) error, readonly bool, maxRows, maxBytes uint32) error {
	return d.execute(sql, params, visit, readonly, maxRows, maxBytes, false)
}

// ExecuteAtomicBatch binds each statement inside one local native transaction.
func (d *DB) ExecuteAtomicBatch(sql string, params []any, visit func(Event) error) error {
	return d.execute(sql, params, visit, false, 1000, 4*1024*1024, true)
}
func (d *DB) execute(sql string, params []any, visit func(Event) error, readonly bool, maxRows, maxBytes uint32, atomic bool) error {
	if len(sql) == 0 || len(sql) > 1024*1024 || len(params) > 100000 {
		return errors.New("SQL or bind count outside limits")
	}
	if !d.mu.TryLock() {
		return &Error{int32(C.ATOMDB_BUSY), "database operation in progress"}
	}
	defer d.mu.Unlock()
	if d.h == 0 {
		return errors.New("closed database")
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	text := C.CBytes([]byte(sql))
	defer C.free(text)
	var values *C.atomdb_value
	var allocations []unsafe.Pointer
	defer func() {
		for _, p := range allocations {
			C.free(p)
		}
	}()
	if len(params) > 0 {
		values = (*C.atomdb_value)(C.calloc(C.size_t(len(params)), C.size_t(C.sizeof_atomdb_value)))
		if values == nil {
			return errors.New("allocation failed")
		}
		defer C.free(unsafe.Pointer(values))
		total := 0
		for i, p := range params {
			v := &unsafe.Slice(values, len(params))[i]
			bindBytes := func(b []byte, tag C.uint32_t) error {
				total += len(b)
				if len(b) > 16*1024*1024 || total > 32*1024*1024 {
					return errors.New("bind byte limit")
				}
				v.tag = tag
				v.len = C.size_t(len(b))
				if len(b) > 0 {
					ptr := C.CBytes(b)
					allocations = append(allocations, ptr)
					v.bytes = (*C.uint8_t)(ptr)
				}
				return nil
			}
			switch x := p.(type) {
			case nil:
				v.tag = C.ATOMDB_NULL
			case int:
				v.tag = C.ATOMDB_INTEGER
				v.integer = C.int64_t(x)
			case int64:
				v.tag = C.ATOMDB_INTEGER
				v.integer = C.int64_t(x)
			case uint64:
				v.tag = C.ATOMDB_UNSIGNED
				v.unsigned_value = C.uint64_t(x)
			case float64:
				if math.IsNaN(x) || math.IsInf(x, 0) {
					return errors.New("nonfinite number")
				}
				v.tag = C.ATOMDB_REAL
				v.real = C.double(x)
			case bool:
				v.tag = C.ATOMDB_BOOLEAN
				if x {
					v.unsigned_value = 1
				}
			case string:
				if err := bindBytes([]byte(x), C.ATOMDB_TEXT); err != nil {
					return err
				}
			case []byte:
				if err := bindBytes(x, C.ATOMDB_BLOB); err != nil {
					return err
				}
			default:
				return fmt.Errorf("unsupported parameter type %T", p)
			}
		}
	}
	var h C.uintptr_t
	var v *visitor
	if visit != nil {
		v = &visitor{fn: visit}
		obj := cgo.NewHandle(v)
		defer obj.Delete()
		h = C.uintptr_t(obj)
	}
	ro := C.int(0)
	if readonly {
		ro = 1
	}
	remote := C.int(0)
	if d.remote {
		remote = 1
	}
	batch := C.int(0)
	if atomic {
		if d.remote || readonly {
			return errors.New("atomic batch requires local writable database")
		}
		batch = 1
	}
	rc := C.atomdb_go_sql(d.h, (*C.uint8_t)(text), C.size_t(len(sql)), values, C.size_t(len(params)), h, ro, remote, C.uint32_t(maxRows), C.uint32_t(maxBytes), batch)
	if rc != 0 && v != nil && v.err != nil {
		if d.remote {
			return fmt.Errorf("%w: callback: %v", nativeError(rc), v.err)
		}
		return v.err
	}
	return nativeError(rc)
}
